//! Authored Material Rack topology, scoped overrides and literal operations.
use super::*;
use crate::editing::{cleared_pattern_body, snap_note_gate, transform, StageEdit};
use crate::layout::{MaterialEditScope, TileId};
use crate::radial::QuantizeMode;
use cadence_core::domain::NoteGate;
use cadence_core::material::{ArpMode, TransformOp};

impl SelectionPlan<'_> {
    fn scope(&self, tile: TileId) -> Result<MaterialEditScope> {
        self.workspace
            .layout()
            .deck(tile)
            .filter(|d| d.kind == DeckKind::Pattern)
            .map(|d| d.state.material.edit_scope)
            .context("Material Rack closed")
    }

    pub(super) fn stage(&self, operation: StageEdit) -> Result<EditDecision> {
        let project = self.document.authored_project();
        let source = |id| project.node(id).context("Material node missing");
        let write = match operation {
            StageEdit::Side {
                tile,
                node,
                slot,
                expected,
                with,
            } => {
                ensure!(
                    self.workspace.layout().focus() == tile,
                    "Material Rack focus changed"
                );
                self.scope(tile)?.ensure_stage_editable()?;
                let mut stage = source(node)?.clone();
                let NodeBody::Apply { side, .. } = &mut stage.body else {
                    bail!("Stage no longer has a side input");
                };
                let input = side.get_mut(slot).context("Side input missing")?;
                ensure!(*input == expected, "Side input changed");
                if *input == with {
                    return Ok(EditDecision::Unchanged);
                }
                *input = with;
                let label = format!(
                    "Swapped side input on {} → {}",
                    stage.display_name(),
                    source(with)?.display_name()
                );
                SongEdit::new(vec![Edit::PutNode { node: stage }], label).material()
            }

            StageEdit::Root { tile, kind } => {
                if let Some(tile) = tile {
                    self.scope(tile)?;
                }
                use crate::radial::RootMaterialKind;
                use cadence_core::material::{NodeBody, ValuePoint, ValueUnit};
                use cadence_core::params::ValueMode;

                let period = project.time_signature_at(0).steps_per_bar().max(1) as u32;
                let (base_name, body) = match kind {
                    RootMaterialKind::Notes => (
                        "Notes",
                        NodeBody::Notes {
                            length_steps: period,
                            events: Vec::new(),
                        },
                    ),
                    RootMaterialKind::Rhythm => (
                        "Rhythm",
                        NodeBody::Rhythm {
                            steps: vec![false; period as usize],
                        },
                    ),
                    RootMaterialKind::Values => (
                        "Curve",
                        NodeBody::Values {
                            unit: ValueUnit::Normalized,
                            period,
                            mode: ValueMode::Ramp,
                            points: vec![
                                ValuePoint {
                                    step: 0,
                                    value: 0.25,
                                },
                                ValuePoint {
                                    step: (period / 2).max(1),
                                    value: 0.75,
                                },
                            ],
                        },
                    ),
                };
                let name = crate::unique_name_in(
                    base_name,
                    project.nodes.iter().filter_map(Node::name_str),
                );

                self.document.apply_create_node(Some(name), body, tile)?
            }
            StageEdit::Branch { tile, node, preset } => {
                if let Some(tile) = tile {
                    self.scope(tile)?;
                }
                let (suffix, body) = preset
                    .branch(node, project.node_type(node)?)
                    .context("Branch is unavailable for this source type")?;
                let name = format!("{} · {suffix}", source(node)?.display_name());
                self.document.apply_create_node(Some(name), body, tile)?
            }
            StageEdit::Insert { tile, name, body } => {
                let scope = self.scope(tile)?;
                let source = body.main_source().context("No stage input")?;
                let name = crate::unique_name(
                    &name,
                    project.nodes.iter().filter_map(Node::name_str),
                    Some(120),
                );
                let id = self.document.fresh_ids(1)?[0];
                let mut stage = Node::named(id, name.clone(), body);
                let edits = match scope {
                    MaterialEditScope::SharedSource => vec![Edit::InsertStage { node: stage }],
                    MaterialEditScope::PlacementLocal(_) => {
                        bail!("Choose Source, Section or Visit before inserting a stage")
                    }
                    MaterialEditScope::ThisVisit(_) | MaterialEditScope::SharedSection(_) => {
                        let authored = scope.authored_stage_id(project, source);
                        let effective = project
                            .resolve_node_override(scope.override_scope(), authored)
                            .0;
                        let mut edits = Vec::new();
                        // An override is recursive. Preserve the original contents as
                        // an upstream node before substituting its output.
                        let input = if effective == authored {
                            let copy = self.document.fresh_ids(2)?[1];
                            edits.push(Edit::ForkNode {
                                source: effective,
                                id: copy,
                                name: None,
                            });
                            copy
                        } else {
                            effective
                        };
                        stage.body = stage
                            .body
                            .with_main_source(input)
                            .context("Stage cannot receive input")?;
                        edits.push(Edit::PutNode { node: stage });
                        edits.push(scope.override_edit(authored, Some(id))?);
                        self.document.inherit_material_drivers(&mut edits)?;
                        edits
                    }
                };

                SongEdit::new(edits, format!("Added stage {name}")).focus(EditFocus::Visit(
                    Visit::Stage {
                        tile,
                        node: id,
                        step: None,
                        promote_output: scope.override_scope().is_none(),
                    },
                ))
            }
            StageEdit::Fork { tile, node } => {
                let scope = self.scope(tile)?;
                if scope.override_scope().is_some() {
                    let authored = scope.authored_stage_id(project, node);
                    let id = self.document.fresh_ids(1)?[0];
                    let name = crate::unique_name_in(
                        &format!("{} · Fork", source(node)?.display_name()),
                        project.nodes.iter().filter_map(Node::name_str),
                    );
                    let mut edits = vec![
                        Edit::ForkNode {
                            source: node,
                            id,
                            name: Some(name.clone()),
                        },
                        scope.override_edit(authored, Some(id))?,
                    ];
                    self.document.inherit_material_drivers(&mut edits)?;
                    SongEdit::new(edits, format!("Forked {name}")).focus(EditFocus::Visit(
                        Visit::Stage {
                            tile,
                            node: id,
                            step: None,
                            promote_output: false,
                        },
                    ))
                } else {
                    self.document.apply_fork_node(node, None, Some(tile))?
                }
            }
            StageEdit::Inherit { tile, node } => {
                let edit = match self.scope(tile)? {
                    MaterialEditScope::ThisVisit(id) => self
                        .document
                        .apply_set_instance_node_override(id, node, None)?,
                    MaterialEditScope::SharedSection(id) => self
                        .document
                        .apply_set_section_node_override(id, node, None)?,
                    _ => bail!("Choose a section or a visit before clearing an override"),
                };
                edit.focus(EditFocus::Visit(Visit::Stage {
                    tile,
                    node,
                    step: None,
                    promote_output: false,
                }))
            }
            StageEdit::Transform { node, op } => {
                let step = self.workspace.pattern_state().position.step();
                match op.prepare(project, node, self.material.key_at(step))? {
                    transform::Change::Wrap(op) => {
                        self.document
                            .apply_wrap(ChainSite::Node(node), op, Vec::new(), None)?
                    }
                    transform::Change::Replace { node, label } => {
                        let write = SongEdit::new(vec![Edit::PutNode { node }], label).material();
                        if matches!(op, radial::PatternQuickTransform::HalveLength) {
                            write.focus(EditFocus::Voice {
                                step,
                                voice: 0,
                                grouped: false,
                            })
                        } else {
                            write
                        }
                    }
                }
            }
            StageEdit::Quantize { node, step, mode } => {
                return self.quantize(source(node)?.clone(), step, mode)
            }
            StageEdit::Interpolation(node, mode) => {
                let scope = self.scope(self.workspace.layout().focus())?;
                let authored = scope.authored_stage_id(project, node);
                let (effective, _) =
                    project.resolve_node_override(scope.override_scope(), authored);
                self.document.value_mode_edit(effective, mode)?.material()
            }
            StageEdit::Mode(id) => {
                let mut node = source(id)?.clone();
                let next_label = match &mut node.body {
                    NodeBody::Apply {
                        op: TransformOp::Arp { mode, .. },
                        ..
                    } => {
                        let idx = ArpMode::ALL.iter().position(|m| m == mode).unwrap_or(0);
                        let next = ArpMode::ALL[(idx + 1) % ArpMode::ALL.len()];
                        *mode = next;
                        next.label()
                    }
                    _ => return Ok(EditDecision::Unchanged),
                };

                SongEdit::new(
                    vec![Edit::PutNode { node }],
                    format!("Arp mode → {next_label}"),
                )
                .material()
            }
            StageEdit::Clear(id) => {
                let src = source(id)?;
                let Some(body) = cleared_pattern_body(&src.body) else {
                    return Ok(EditDecision::Notice(
                        "No authored notes, hits or overrides to clear".into(),
                    ));
                };
                SongEdit::new(
                    vec![Edit::PutNode {
                        node: Node {
                            body,
                            ..src.clone()
                        },
                    }],
                    format!("Cleared {}", src.display_name()),
                )
                .material()
                .focus(EditFocus::ClearMaterial)
            }
            StageEdit::ClearPitch { node, midi } => {
                return self.clear_pitch(source(node)?.clone(), midi)
            }
        };
        Ok(EditDecision::Write(write))
    }

    /// Trigger offsets belong to the whole chord. Each voice owns its gate.
    fn quantize(&self, mut node: Node, step: usize, mode: QuantizeMode) -> Result<EditDecision> {
        let NodeBody::Notes { events, .. } = &mut node.body else {
            bail!("Quantize applies to editable Notes patterns");
        };
        let selection = self.workspace.pattern_selection();
        let grouped = selection.matches_context(Some(node.id), self.workspace.pattern_scope())
            && !selection.selected_notes.is_empty();
        let at_cursor = events.iter().any(|ev| ev.step as usize == step);
        let mut changed = 0;
        for event in events {
            let at = event.step as usize;
            let (root, scale) = self.material.key_at(at);
            let selected = |pitch: Pitch| {
                if grouped {
                    selection
                        .selected_notes
                        .contains(&(at, pitch.midi(root, scale)))
                } else {
                    !at_cursor || at == step
                }
            };
            let mut touched = false;
            let mut hit = false;
            let mut quantize = |pitch, gate: &mut NoteGate| {
                if selected(pitch) {
                    hit = true;
                    if matches!(mode, QuantizeMode::Gate | QuantizeMode::Both) {
                        let next = NoteGate::clamped(snap_note_gate(gate.as_f32()));
                        touched |= next != *gate;
                        *gate = next;
                    }
                }
            };
            quantize(event.pitch, &mut event.gate);
            for tone in event.chord_tones_mut() {
                quantize(tone.pitch, &mut tone.gate);
            }
            if hit
                && matches!(mode, QuantizeMode::Start | QuantizeMode::Both)
                && event.offset() != 0.0
            {
                event.set_offset(0.0)?;
                touched = true;
            }
            if touched {
                changed += 1;
            }
        }
        if changed == 0 {
            return Ok(EditDecision::Notice(
                "Notes are already quantized to grid".into(),
            ));
        }
        let kind = match mode {
            QuantizeMode::Start => "start",
            QuantizeMode::Gate => "gate",
            QuantizeMode::Both => "start & gate",
        };
        let label = format!(
            "Quantized {changed} note{} ({kind})",
            if changed == 1 { "" } else { "s" }
        );
        Ok(EditDecision::Write(
            SongEdit::new(vec![Edit::PutNode { node }], label).material(),
        ))
    }

    fn clear_pitch(&self, mut node: Node, midi: u8) -> Result<EditDecision> {
        let NodeBody::Notes { events, .. } = &mut node.body else {
            return Ok(EditDecision::Unchanged);
        };
        let mut removed = 0;
        events.retain_mut(|event| {
            let (root, scale) = self.material.key_at(event.step as usize);
            editing::retain_pitches(event, |pitch| {
                let matches = pitch.midi(root, scale) == midi;
                removed += usize::from(matches);
                !matches
            })
        });
        let (root, scale) = self
            .material
            .key_at(self.workspace.pattern_state().position.step());
        let name = cadence_core::music::note_name_in_key(
            midi,
            cadence_core::music::key_prefers_flats(root, scale),
        );
        if removed == 0 {
            return Ok(EditDecision::Notice(format!("No notes on {name} to clear")));
        }
        let label = format!(
            "Cleared {removed} {name} note{}",
            if removed == 1 { "" } else { "s" }
        );
        Ok(EditDecision::Write(
            SongEdit::new(vec![Edit::PutNode { node }], label)
                .material()
                .focus(EditFocus::ClearMaterial),
        ))
    }
}
