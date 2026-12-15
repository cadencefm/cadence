//! A node written out: what it yields over a stretch of its own steps, as a definition
//! that reads nothing else.
//!
//! The node is read for itself, apart from the song. Notes are written where they are
//! struck, each strike a note of its own that sounds every time: the passes a note sat
//! out, the chances drawn and the strikes of a retrigger are what was read, and are not
//! written again as conditions. A rhythm is written as a hit wherever anything is
//! struck in the step. A curve is written as a point a step, and moves between them as
//! the node does.
//!
//! Notes can be written out as something else as well, over one round of them: as the
//! rhythm they are struck in, and as the line they take through the scale.

use crate::walk::{Unread, Walk};
use cadence_id::NodeId;
use cadence_model::material::kind::{Kind, ValueUnit, DEGREES};
use cadence_model::material::node::Body;
use cadence_music::curve::{Point, ValueMode};
use cadence_music::note::{Note, Probability, Retrigger, StepCondition, Written};
use cadence_music::pitch::Pitch;

/// Why a node was not written out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfrozen {
    Unread(Unread),
    /// The stretch is not one of 1 to `most` steps that the node's clock reaches.
    Stretch {
        most: u32,
    },
}

impl From<Unread> for Unfrozen {
    fn from(why: Unread) -> Self {
        Self::Unread(why)
    }
}

impl<'a> Walk<'a> {
    /// What a node yields over `steps` of its own steps from `from`, written out. The
    /// definition is of the node's kind and `steps` long; whoever makes a node of it,
    /// or puts it in a node's place, is told by the model whether it can be one.
    pub fn frozen(&mut self, node: NodeId, from: i64, steps: u32) -> Result<Body, Unfrozen> {
        let seat = self.alone();
        let kind = self.resolved(node, &seat.place)?.kind;
        let most = kind.longest();
        let reached = from.checked_add(i64::from(steps)).is_some();
        if !(1..=most).contains(&steps) || !reached {
            return Err(Unfrozen::Stretch { most });
        }
        let at = |step: u32| from + i64::from(step);
        let body = match kind {
            Kind::Notes => {
                let mut written = Written::new();
                for step in 0..steps {
                    let struck = self.notes(node, at(step), &seat)?;
                    let struck = struck.iter().map(|sounding| Note {
                        offset: sounding.offset,
                        tones: sounding.tones,
                        condition: StepCondition::ALWAYS,
                        probability: Probability::CERTAIN,
                        retrigger: Retrigger::ONCE,
                    });
                    let struck: Vec<Note> = struck.collect();
                    if !struck.is_empty() {
                        written.write(step, Some(&struck));
                    }
                }
                Body::Notes {
                    length_steps: steps,
                    written,
                }
            }
            Kind::Rhythm => {
                let mut hit = Vec::with_capacity(steps as usize);
                for step in 0..steps {
                    hit.push(!self.hits(node, at(step), &seat)?.is_empty());
                }
                Body::Rhythm { steps: hit }
            }
            Kind::Values(unit) => {
                let mut points = Vec::with_capacity(steps as usize);
                for step in 0..steps {
                    let value = self.curve(node, at(step) as f64, &seat)?;
                    points.push(Point { step, value });
                }
                Body::Values {
                    unit,
                    period: steps,
                    mode: self.mode(node, &seat.place, 0)?,
                    points,
                }
            }
        };
        Ok(body)
    }

    /// How many steps one round of a node of notes takes, when something of `kind` may
    /// be written out that long.
    fn round(&mut self, node: NodeId, kind: Kind) -> Result<u32, Unfrozen> {
        let seat = self.alone();
        let resolved = self.resolved(node, &seat.place)?;
        if resolved.kind != Kind::Notes {
            return Err(Unread::Kind(node).into());
        }
        let most = kind.longest();
        let steps = u32::try_from(resolved.period).ok();
        let steps = steps.filter(|steps| (1..=most).contains(steps));
        steps.ok_or(Unfrozen::Stretch { most })
    }

    /// The rhythm a node of notes is struck in, over one round of it: a hit at every
    /// step a note is struck in.
    pub fn rhythm_of(&mut self, node: NodeId) -> Result<Body, Unfrozen> {
        let steps = self.round(node, Kind::Rhythm)?;
        let seat = self.alone();
        let mut hit = Vec::with_capacity(steps as usize);
        for step in 0..steps {
            hit.push(!self.hits(node, i64::from(step), &seat)?.is_empty());
        }
        Ok(Body::Rhythm { steps: hit })
    }

    /// The line a node of notes takes through the scale, over one round of it: a held
    /// curve of degrees, counted from the root, with a point wherever the first note
    /// struck in a step is on another degree than the one before. A fixed note counts
    /// as the degree it is spelled as in the key it is read in.
    pub fn contour_of(&mut self, node: NodeId) -> Result<Body, Unfrozen> {
        let unit = ValueUnit::Degrees;
        let steps = self.round(node, Kind::Values(unit))?;
        let seat = self.alone();
        let mut points: Vec<Point> = Vec::new();
        for step in 0..steps {
            let struck = self.notes(node, i64::from(step), &seat)?;
            let first = struck
                .iter()
                .min_by(|a, b| a.offset.get().total_cmp(&b.offset.get()));
            let Some(first) = first else {
                continue;
            };
            let degree = match first.tones.lead().pitch {
                Pitch::Degree(degree) => degree,
                Pitch::Midi(note) => first.key.spell(note),
            };
            let within = i32::from(*DEGREES.start())..=i32::from(*DEGREES.end());
            let value = degree.place().clamp(*within.start(), *within.end()) as f32;
            if points.last().is_none_or(|last| last.value != value) {
                points.push(Point { step, value });
            }
        }
        if points.is_empty() {
            points.push(Point {
                step: 0,
                value: 0.0,
            });
        }
        Ok(Body::Values {
            unit,
            period: steps,
            mode: ValueMode::Hold,
            points,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{at, curve, degree, fixed, n, node, notes, rhythm, song, stage};
    use cadence_model::material::transform::Transform;
    use cadence_model::project::Project;
    use cadence_music::note::{NoteGate, Velocity};
    use cadence_sound::filter_grooves::GrooveBank;

    fn frozen(project: &Project, node: u64, from: i64, steps: u32) -> Result<Body, Unfrozen> {
        let grooves = GrooveBank::empty();
        Walk::new(project.parts(), &grooves).frozen(n(node), from, steps)
    }

    /// The project with a node written out added to it as node 9.
    fn with_frozen(project: &Project, source: u64, from: i64, steps: u32) -> Project {
        let body = frozen(project, source, from, steps).expect("the node is written out");
        let added = project.edited([node(9, body)]);
        added.expect("a node written out is a node")
    }

    #[test]
    fn notes_written_out_sound_as_the_node_did_over_the_stretch() {
        // Four degrees, the second late in its step and struck three times, read
        // backwards and at half speed from its third step.
        let late = cadence_music::note::Note {
            retrigger: Retrigger::new(3).unwrap(),
            ..at(degree(2), 0.25)
        };
        let written = [(0, degree(1)), (1, late), (2, degree(3)), (3, degree(4))];
        let slowed = stage(Transform::TimeScale { num: 1, den: 2 }, 2, &[]);
        let nodes = [
            (1, notes(4, &written)),
            (2, stage(Transform::Reverse, 1, &[])),
            (3, slowed),
        ];
        let project = with_frozen(&song(nodes), 3, 2, 8);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let mut heard = 0;
        for step in 0..8 {
            let source = walk.notes(n(3), 2 + step, &seat).unwrap();
            let copy = walk.notes(n(9), step, &seat).unwrap();
            // A step's notes come in no order of their own; what is written is in the
            // order struck.
            let sounded = |notes: &[crate::notes::Sounding<'_>]| -> Vec<(u32, u8)> {
                let sounded = notes.iter().map(|note| {
                    let lead = note.sounded().lead();
                    (
                        (note.offset.get() * 1000.0).round() as u32,
                        lead.pitch.get(),
                    )
                });
                let mut sounded: Vec<_> = sounded.collect();
                sounded.sort_unstable();
                sounded
            };
            assert_eq!(sounded(&copy), sounded(&source), "step {step}");
            heard += copy.len();
        }
        // Each strike of the retrigger is a note of its own.
        assert_eq!(heard, 6);
        let Some(Body::Notes { written, .. }) = project.nodes().get(n(9)).map(|node| node.body())
        else {
            panic!("notes are written out as notes");
        };
        assert!(written.notes().all(|(_, note)| note.is_unconditional()));
    }

    #[test]
    fn a_rhythm_is_written_out_as_a_hit_wherever_anything_is_struck() {
        let nodes = [
            (1, rhythm("x..x.x..")),
            (2, stage(Transform::Reverse, 1, &[])),
        ];
        let body = frozen(&song(nodes), 2, 0, 8);
        assert_eq!(body, Ok(rhythm("..x.x..x")));
        // A stretch may begin anywhere on the node's clock, before its first step too.
        let nodes = [(1, rhythm("x..x.x.."))];
        assert_eq!(frozen(&song(nodes), 1, -2, 4), Ok(rhythm("..x.")));
    }

    #[test]
    fn a_curve_is_written_out_as_a_point_a_step_and_moves_as_the_node_does() {
        let unit = ValueUnit::Normalized;
        let ramp = curve(unit, ValueMode::Ramp, 4, &[(0, 0.0), (2, 1.0)]);
        let nodes = [(1, ramp), (2, stage(Transform::Reverse, 1, &[]))];
        let project = with_frozen(&song(nodes), 2, 0, 4);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        for step in 0..4 {
            let source = walk.curve(n(2), step as f64, &seat).unwrap();
            let copy = walk.curve(n(9), step as f64, &seat).unwrap();
            assert_eq!(copy, source, "step {step}");
        }
        let Some(Body::Values { mode, period, .. }) =
            project.nodes().get(n(9)).map(|node| node.body())
        else {
            panic!("a curve is written out as a curve");
        };
        assert_eq!((*mode, *period), (ValueMode::Ramp, 4));
    }

    #[test]
    fn notes_are_written_out_as_the_rhythm_they_are_struck_in() {
        // Two notes over four steps, the second late in its step, read backwards.
        let written = [(0, degree(1)), (1, at(degree(3), 0.5))];
        let nodes = [
            (1, notes(4, &written)),
            (2, stage(Transform::Reverse, 1, &[])),
        ];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        assert_eq!(walk.rhythm_of(n(1)), Ok(rhythm("xx..")));
        // Backwards, the first note is struck last, and the late one in the step that
        // mirrors the one it began in.
        assert_eq!(walk.rhythm_of(n(2)), Ok(rhythm(".x.x")));
        // A rhythm is not notes.
        let project = song([(1, rhythm("x."))]);
        let mut walk = Walk::new(project.parts(), &grooves);
        let not_notes = Unfrozen::Unread(Unread::Kind(n(1)));
        assert_eq!(walk.rhythm_of(n(1)), Err(not_notes));
        assert_eq!(walk.contour_of(n(1)), Err(not_notes));
    }

    #[test]
    fn notes_are_written_out_as_the_line_they_take_through_the_scale() {
        // The first note struck in a step counts; a step with none holds the line; a
        // fixed note is the degree it is spelled as, and E above middle C is the third.
        let written = [
            (0, degree(1)),
            (1, at(degree(5), 0.5)),
            (1, degree(3)),
            (3, crate::fixture::fixed(64)),
            (4, degree(4)),
        ];
        let project = song([(1, notes(6, &written))]);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let points = [(0, 0.0), (1, 2.0), (4, 3.0)];
        let line = curve(ValueUnit::Degrees, ValueMode::Hold, 6, &points);
        assert_eq!(walk.contour_of(n(1)), Ok(line));
        // Notes with nothing in them are a flat line.
        let project = song([(1, notes(2, &[]))]);
        let mut walk = Walk::new(project.parts(), &grooves);
        let flat = curve(ValueUnit::Degrees, ValueMode::Hold, 2, &[(0, 0.0)]);
        assert_eq!(walk.contour_of(n(1)), Ok(flat));
    }

    /// A first degree, a rest, the G above middle C as a fixed note, and a third
    /// degree.
    fn lead() -> Body {
        let written = [(0, degree(1)), (2, fixed(67)), (3, degree(3))];
        notes(4, &written)
    }

    #[test]
    fn notes_a_stage_has_moved_are_written_out_as_the_line_they_sound() {
        let lift = curve(ValueUnit::Degrees, ValueMode::Hold, 4, &[(0, 2.0)]);
        let nodes = [
            (1, lead()),
            (2, lift),
            (3, stage(Transform::Follow, 1, &[2])),
        ];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let line = |points: &[(u32, f32)]| curve(ValueUnit::Degrees, ValueMode::Hold, 4, points);
        assert_eq!(
            walk.contour_of(n(1)),
            Ok(line(&[(0, 0.0), (2, 4.0), (3, 2.0)]))
        );
        // Two degrees up, the first degree is the third and the third the fifth. The
        // fixed note stays the fifth, so the last two steps are one point.
        assert_eq!(walk.contour_of(n(3)), Ok(line(&[(0, 2.0), (2, 4.0)])));
    }

    #[test]
    fn the_rhythm_and_the_line_of_notes_put_together_again_sound_the_same_pitches() {
        let project = song([(1, lead())]);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let rhythm = walk.rhythm_of(n(1)).expect("the rhythm of notes");
        let line = walk.contour_of(n(1)).expect("the line of notes");
        let made = Transform::NotesFromValues {
            degree_offset: 0,
            velocity: Velocity::DEFAULT,
            gate: NoteGate::DEFAULT,
        };
        let together = [
            node(10, rhythm),
            node(11, line),
            node(12, stage(made, 11, &[10])),
        ];
        let project = project.edited(together);
        let project = project.expect("notes made of the line over the rhythm are a node");
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let mut pitches = |node| {
            let mut pitches = Vec::new();
            for step in 0..8 {
                let struck = walk.notes(n(node), step, &seat).unwrap();
                let sounded = struck.iter().map(|note| note.sounded().lead().pitch.get());
                pitches.extend(sounded.map(|pitch| (step, pitch)));
            }
            pitches
        };
        let twice_round = [(0, 60), (2, 67), (3, 64), (4, 60), (6, 67), (7, 64)];
        assert_eq!(pitches(1), twice_round);
        assert_eq!(pitches(12), twice_round);
    }

    #[test]
    fn a_stretch_is_as_long_as_its_kind_is_written_over_and_within_the_clock() {
        let project = song([(1, rhythm("x.")), (2, notes(1, &[(0, degree(1))]))]);
        let most = Kind::Rhythm.longest();
        assert_eq!(frozen(&project, 1, 0, 0), Err(Unfrozen::Stretch { most }));
        let past = frozen(&project, 2, 0, most + 1);
        assert_eq!(past, Err(Unfrozen::Stretch { most }));
        let off_the_clock = frozen(&project, 1, i64::MAX - 1, 2);
        assert_eq!(off_the_clock, Err(Unfrozen::Stretch { most }));
        assert!(frozen(&project, 1, 0, most).is_ok());
    }
}
