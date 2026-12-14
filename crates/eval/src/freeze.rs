//! Freezing: a node's evaluated output over a range of steps, written out as a literal node.
use anyhow::Context;
use std::sync::Arc;
use cadence_dsp::env::CompiledFilterPattern;
use cadence_model::material::Edit;
use crate::evaluator::Evaluator;
use cadence_model::material::Id;
use cadence_sound::mixer::LiveFlags;
use cadence_model::material::Node;
use cadence_model::material::NodeBody;
use cadence_model::material::NodeType;
use cadence_model::material::Project;
use anyhow::Result;
use cadence_playback::score::ScoreWindow;
use cadence_model::material::ValuePoint;
use anyhow::ensure;
use crate::evaluate::evaluate_notes_into;
use cadence_model::material::MAX_LITERAL_STEPS;

impl Evaluator<'_> {
    /// `source`'s output for `length` steps from `start`, as a new literal node with identity
    /// `id`. The caller adds it to the project with `Edit::PutNode`.
    pub fn freeze(
        &self,
        source: Id,
        id: Id,
        name: Option<&str>,
        start: i64,
        length: usize,
    ) -> Result<Node> {
        ensure!(
            self.project.node(id).is_none(),
            "New node identity is already used"
        );
        ensure!(
            (1..=MAX_LITERAL_STEPS).contains(&length),
            "Freeze range must have 1..={MAX_LITERAL_STEPS} steps"
        );
        let body = match self.project.node_type(source)? {
            NodeType::Notes => {
                let mut events = Vec::new();
                let mut buf = Vec::with_capacity(4);
                for i in 0..length {
                    buf.clear();
                    let time = start
                        .checked_add(i as i64)
                        .context("Freeze clock overflow")?;
                    evaluate_notes_into(self.project, source, time, &mut buf)?;
                    for eval_ev in buf.drain(..) {
                        let mut ev = eval_ev.event;
                        ev.step = i as u32;
                        ev.set_offset_clamped(eval_ev.offset);
                        ev.clear_triggers();
                        events.push(ev);
                    }
                }
                NodeBody::Notes {
                    length_steps: length as u32,
                    events,
                }
            }
            NodeType::Rhythm => NodeBody::Rhythm {
                steps: self
                    .preview_node(source, start, length)?
                    .into_iter()
                    .map(|p| p.value.active())
                    .collect(),
            },
            NodeType::Values(unit) => {
                let mode = self.project.value_mode(source)?;
                NodeBody::Values {
                    unit,
                    period: length as u32,
                    mode,
                    points: (0..length)
                        .map(|i| {
                            Ok(ValuePoint {
                                step: i as u32,
                                value: self.value_at(source, start as f64 + i as f64)?,
                            })
                        })
                        .collect::<Result<_>>()?,
                }
            }
        };
        Ok(Node::with_name(id, name, body))
    }
}

/// Apply `edits` as one transaction if the edited project also compiles, and return its score.
/// The project is unchanged when validation or compilation fails.
pub fn apply_and_compile(
    project: &mut Project,
    edits: &[Edit],
    flags: &LiveFlags,
    filter_grooves: Arc<[CompiledFilterPattern]>,
) -> Result<ScoreWindow> {
    let candidate = project.candidate(edits)?;
    let compiled =
        Evaluator::new(&candidate).compile_validated_with_grooves(flags, &[], filter_grooves)?;
    *project = candidate;
    Ok(compiled)
}
