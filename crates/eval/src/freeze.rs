//! Freezing: a node's evaluated output over a range of steps, written out as a literal node.

// The body of the former `Edit::FreezeNode` arm; to become a function returning the `Node`.
            Edit::FreezeNode {
                source,
                id,
                name,
                start,
                length,
            } => {
                ensure!(
                    self.node(*id).is_none(),
                    "New node identity is already used"
                );
                ensure!(
                    (1..=MAX_LITERAL_STEPS).contains(length),
                    "Freeze range must have 1..={MAX_LITERAL_STEPS} steps"
                );
                let body = match self.node_type(*source)? {
                    NodeType::Notes => {
                        let mut events = Vec::new();
                        let mut buf = Vec::with_capacity(4);
                        for i in 0..*length {
                            buf.clear();
                            let time = start
                                .checked_add(i as i64)
                                .context("Freeze clock overflow")?;
                            cadence_eval::evaluate::evaluate_notes_into(self, *source, time, &mut buf)?;
                            for eval_ev in buf.drain(..) {
                                let mut ev = eval_ev.event;
                                ev.step = i as u32;
                                ev.set_offset_clamped(eval_ev.offset);
                                ev.clear_triggers();
                                events.push(ev);
                            }
                        }
                        NodeBody::Notes {
                            length_steps: *length as u32,
                            events,
                        }
                    }
                    NodeType::Rhythm => NodeBody::Rhythm {
                        steps: self
                            .preview_node(*source, *start, *length)?
                            .into_iter()
                            .map(|p| p.value.active())
                            .collect(),
                    },
                    NodeType::Values(unit) => {
                        let mode = self.value_mode(*source)?;
                        NodeBody::Values {
                            unit,
                            period: *length as u32,
                            mode,
                            points: (0..*length)
                                .map(|i| {
                                    Ok(ValuePoint {
                                        step: i as u32,
                                        value: self.value_at(*source, *start as f64 + i as f64)?,
                                    })
                                })
                                .collect::<Result<_>>()?,
                        }
                    }
                };
                self.nodes.push(Node {
                    id: *id,
                    name: normalized_opt_name(name),
                    body,
                });
            }

// The apply-and-compile functions that were on `Project`:
    /// Apply an atomic transaction, collect unreachable unnamed nodes, and validate the
    /// resulting project without compiling a full score.
    pub fn apply_transaction_validated(&mut self, edits: &[Edit]) -> Result<()> {
        let candidate = self.build_validated_candidate(edits)?;
        *self = candidate;
        Ok(())
    }

    pub fn apply_transaction_with_flags(
        &mut self,
        edits: &[Edit],
        flags: &LiveFlags,
    ) -> Result<ScoreWindow> {
        self.apply_transaction_with_grooves(
            edits,
            flags,
            cadence_sound::filter_patterns::FilterGrooveCatalog::empty_compiled(),
        )
    }

    pub fn apply_transaction_with_grooves(
        &mut self,
        edits: &[Edit],
        flags: &LiveFlags,
        filter_grooves: std::sync::Arc<[cadence_dsp::env::CompiledFilterPattern]>,
    ) -> Result<ScoreWindow> {
        let candidate = self.build_validated_candidate(edits)?;
        let compiled = candidate.compile_validated_with_grooves(flags, &[], filter_grooves)?;
        *self = candidate;
        Ok(compiled)
    }

