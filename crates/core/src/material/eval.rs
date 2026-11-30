//! Pattern type/mode queries, step/value evaluation, previewing, and pitch conversion.

use super::{
    Id, InstanceAt, Lane, LiveFlags, Part, Pattern, PatternKind, PatternType, PatternValue,
    Placement, PlacementSample, PreviewStep, Project, Section, SectionInstance, ValuePoint,
    ValueUnit, MAX_DEPTH, MAX_LITERAL_STEPS, SWING_AMOUNT,
};
use crate::evaluate::EvaluatedEvent;
use crate::music::{self, Step};
use crate::params::ValueMode;
use anyhow::{bail, ensure, Context, Result};
use std::collections::{HashMap, HashSet};

/// What notes are evaluated in: the key that turns degrees into pitches, and the degrees an
/// inherited harmony adds where notes enter a chain. A pattern looked at on its own uses
/// [`Project::definition_context`]; a placement sounding in the song uses
/// [`Project::context_at`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvalContext<'a> {
    pub root_midi: u8,
    pub scale: &'a [i8],
    pub harmony: i16,
}

impl EvalContext<'_> {
    /// The MIDI note `pitch` sounds in this context's key.
    pub fn midi_of(&self, pitch: music::Pitch) -> u8 {
        pitch.midi(self.root_midi, self.scale)
    }
}

/// What a chain takes from the song around it. `false` where the chain sets its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inheritance {
    pub harmony: bool,
    pub feel: bool,
}

/// Evaluate a sorted `Values` breakpoint sequence (`Hold` or wrapped `Ramp`) at arbitrary step time.
///
/// Returns `None` when `period == 0` or `points` is empty so callers can either report an error
/// (`Project::value_inner`) or supply a domain fallback (e.g., `cadence-formats`).
pub fn eval_value_points(
    period: u32,
    mode: ValueMode,
    points: &[ValuePoint],
    time: f64,
) -> Option<f32> {
    if period == 0 || points.is_empty() {
        return None;
    }
    let at = time.rem_euclid(f64::from(period));
    let prior = points
        .iter()
        .rposition(|p| f64::from(p.step) <= at)
        .unwrap_or(points.len() - 1);
    if mode != ValueMode::Ramp || points.len() == 1 {
        return Some(points[prior].value);
    }
    let next = (prior + 1) % points.len();
    let a = points[prior];
    let b = points[next];
    let span = if next > prior {
        f64::from(b.step - a.step)
    } else {
        f64::from(period - a.step + b.step)
    };
    let elapsed = (at - f64::from(a.step)).rem_euclid(f64::from(period));
    Some(a.value + (b.value - a.value) * (elapsed / span.max(1.0)) as f32)
}

impl Project {
    pub fn pattern_type(&self, id: Id) -> Result<PatternType> {
        self.signature(id, 0, &mut HashSet::new(), &mut HashMap::new())
            .map(|x| x.0)
    }
    pub fn pattern_period(&self, id: Id) -> Result<u64> {
        self.signature(id, 0, &mut HashSet::new(), &mut HashMap::new())
            .map(|x| x.1)
    }
    /// Editor coordinate period: literal `Notes`/`Rhythm` use stored length while
    /// derived patterns use their full repeat period.
    pub(crate) fn editor_period(&self, id: Id) -> Result<usize> {
        let pattern = self.pattern(id).context("Source pattern missing")?;
        let period = match &pattern.kind {
            PatternKind::Notes { steps } => steps.len(),
            PatternKind::Rhythm { steps } => steps.len(),
            _ => usize::try_from(self.pattern_period(id)?)
                .context("Source period exceeds editor coordinates")?,
        };
        ensure!(period > 0, "Source period must be positive");
        Ok(period)
    }
    /// Effective interpolation mode for a `Values` pattern, preserving `ValueMode::Ramp`
    /// through derived `Shift`, `Reverse`, `Every`, and `Concat` wrappers.
    pub fn value_mode(&self, id: Id) -> Result<ValueMode> {
        self.value_mode_depth(id, 0)
    }
    fn value_mode_depth(&self, id: Id, depth: usize) -> Result<ValueMode> {
        ensure!(depth < MAX_DEPTH, "Pattern depth exceeds {MAX_DEPTH}");
        let p = self
            .pattern(id)
            .with_context(|| format!("Missing pattern {id}"))?;
        match &p.kind {
            PatternKind::Values { mode, .. } => Ok(*mode),
            PatternKind::SeededValues { .. } => Ok(ValueMode::Hold),
            PatternKind::Shift { source, .. }
            | PatternKind::Reverse { source }
            | PatternKind::TimeScale { source, .. } => self.value_mode_depth(*source, depth + 1),
            PatternKind::Every { base, alt, .. } => {
                if self.value_mode_depth(*base, depth + 1)? == ValueMode::Ramp
                    || self.value_mode_depth(*alt, depth + 1)? == ValueMode::Ramp
                {
                    Ok(ValueMode::Ramp)
                } else {
                    Ok(ValueMode::Hold)
                }
            }
            PatternKind::Concat { parts } => {
                for &part in parts {
                    if self.value_mode_depth(part, depth + 1)? == ValueMode::Ramp {
                        return Ok(ValueMode::Ramp);
                    }
                }
                Ok(ValueMode::Hold)
            }
            _ => Ok(ValueMode::Hold),
        }
    }
    /// The section instance that covers `song_step`, with its section. Instances do not
    /// overlap, so there is at most one.
    pub fn instance_at(&self, song_step: u64) -> Option<(&SectionInstance, &Section)> {
        self.placed_sections().find(|(instance, section)| {
            let start = u64::from(instance.start_step);
            (start..start + u64::from(section.length_steps)).contains(&song_step)
        })
    }

    /// Every instance with its section, in file order.
    pub fn placed_sections(&self) -> impl Iterator<Item = (&SectionInstance, &Section)> {
        self.instances
            .iter()
            .filter_map(|instance| Some((instance, self.section(instance.section)?)))
    }

    /// The song's form: every instance with its section, in the order they play.
    pub fn form(&self) -> Vec<(&SectionInstance, &Section)> {
        let mut form: Vec<_> = self.placed_sections().collect();
        form.sort_by_key(|(instance, _)| instance.start_step);
        form
    }

    /// The instances of one section, in the order they play.
    pub fn instances_of(&self, section: Id) -> Vec<&SectionInstance> {
        let mut instances: Vec<_> = self
            .instances
            .iter()
            .filter(|instance| instance.section == section)
            .collect();
        instances.sort_by_key(|instance| instance.start_step);
        instances
    }

    pub fn section(&self, id: Id) -> Option<&Section> {
        self.sections.iter().find(|section| section.id == id)
    }

    /// The key at a song step: the covering section's, otherwise the song's.
    pub fn key_at(&self, song_step: u64) -> (u8, &[i8]) {
        self.key_for(song_step, None)
    }

    /// The key for an item at `song_step`: when `owner` is `Some`, uses that section's own
    /// key across its whole span (including pickups and tails); otherwise uses the covering
    /// section at `song_step`, falling back to the song's key.
    pub fn key_for(&self, song_step: u64, owner: Option<InstanceAt>) -> (u8, &[i8]) {
        let section = match owner {
            Some(at) => self.section(at.section),
            None => self.instance_at(song_step).map(|(_, section)| section),
        };
        section
            .and_then(|section| section.key.as_ref())
            .map_or((self.root_midi, self.scale.as_slice()), |key| {
                (key.root_midi, key.scale.as_slice())
            })
    }

    /// The harmony at a song step, as the curve and the time it is read at: a section's
    /// harmony runs from its instance's first step, the song's from the start of the song.
    pub fn harmony_at(&self, song_step: u64) -> Option<(Id, u64)> {
        self.harmony_for(song_step, None)
    }

    /// The harmony for an item at `song_step`: when `owner` is `Some`, uses that section's
    /// harmony clocked from `owner.start_step` with signed clamping to step `0` for pickups
    /// before `owner.start_step`; otherwise uses the covering section at `song_step`, falling
    /// back to the song's harmony.
    pub fn harmony_for(&self, song_step: u64, owner: Option<InstanceAt>) -> Option<(Id, u64)> {
        let resolved = match owner {
            Some(at) => self
                .section(at.section)
                .map(|section| (at.start_step, section)),
            None => self
                .instance_at(song_step)
                .map(|(instance, section)| (instance.start_step, section)),
        };
        resolved
            .and_then(|(start_step, section)| {
                let curve = section.harmony?;
                let time = (song_step as i64 - i64::from(start_step)).max(0) as u64;
                Some((curve, time))
            })
            .or_else(|| Some((self.harmony?, song_step)))
    }

    /// The context a chain's notes are evaluated in when they sound at `song_step`: the
    /// key there, and the harmony there when the chain inherits one.
    pub fn context_at(&self, song_step: u64, inherits: Inheritance) -> EvalContext<'_> {
        self.context_for(song_step, None, inherits)
    }

    /// The context a chain's notes are evaluated in at `song_step` with optional owning
    /// section instance (for `Own`-context section/instance items including pickups and tails).
    pub fn context_for(
        &self,
        song_step: u64,
        owner: Option<InstanceAt>,
        inherits: Inheritance,
    ) -> EvalContext<'_> {
        let (root_midi, scale) = self.key_for(song_step, owner);
        let harmony = match self.harmony_for(song_step, owner) {
            Some((curve, time)) if inherits.harmony => self
                .value_inner(curve, time as f64)
                .map_or(0, |degrees| degrees.round() as i16),
            _ => 0,
        };
        EvalContext {
            root_midi,
            scale,
            harmony,
        }
    }
    /// The swing a chain's events take from the song when it inherits the feel.
    pub fn feel_for(&self, inherits: Inheritance) -> f32 {
        match self.feel {
            Some(amount) if inherits.feel => {
                amount.clamp(*SWING_AMOUNT.start(), *SWING_AMOUNT.end())
            }
            _ => 0.0,
        }
    }
    /// A pattern on its own: the song's key and no inherited harmony. This is what the
    /// Pattern deck, previews and the Bank show.
    pub fn definition_context(&self) -> EvalContext<'_> {
        EvalContext {
            root_midi: self.root_midi,
            scale: &self.scale,
            harmony: 0,
        }
    }
    /// The primary value of a pattern at a step, on its own.
    pub fn evaluate_pattern(&self, id: Id, time: i64) -> Result<PatternValue> {
        self.pattern_type(id)?;
        self.evaluate_inner(&self.definition_context(), id, time, 0)
    }
    pub(super) fn evaluate_inner(
        &self,
        ctx: &EvalContext<'_>,
        id: Id,
        time: i64,
        depth: usize,
    ) -> Result<PatternValue> {
        self.evaluate_memoized(ctx, id, time, depth, &mut HashMap::new())
    }
    fn evaluate_memoized(
        &self,
        ctx: &EvalContext<'_>,
        id: Id,
        time: i64,
        depth: usize,
        memo: &mut HashMap<(Id, i64), PatternValue>,
    ) -> Result<PatternValue> {
        ensure!(
            depth < MAX_DEPTH,
            "Pattern evaluation exceeds dependency bound"
        );
        // Key by `(id, time)` because temporal operators (`Shift`, `Reverse`,
        // `TimeScale`, `Concat`) sample shared DAG sources at different times.
        if let Some(value) = memo.get(&(id, time)) {
            return Ok(value.clone());
        }
        let earliest_step = |buf: Vec<EvaluatedEvent>| -> Step {
            buf.into_iter()
                .min_by(|a, b| a.offset.total_cmp(&b.offset))
                .map_or_else(Step::default, |e| e.step)
        };
        let p = self
            .pattern(id)
            .with_context(|| format!("Missing pattern {id}"))?;
        let value = match &p.kind {
            PatternKind::Notes { steps } => {
                ensure!(!steps.is_empty(), "Empty note source");
                let mut step = steps[time.rem_euclid(steps.len() as i64) as usize].clone();
                let cycle = time.div_euclid(steps.len() as i64);
                let condition = step.condition;
                step.active &= cycle.rem_euclid(i64::from(condition.every.max(1)))
                    == i64::from(condition.turn.saturating_sub(1));
                step.source_part = None;
                // Written notes are where an inherited harmony enters a chain.
                shift_degrees(&mut step, ctx.harmony);
                PatternValue::Notes(step)
            }
            PatternKind::Rhythm { steps } => {
                ensure!(!steps.is_empty(), "Empty rhythm source");
                PatternValue::Rhythm(steps[time.rem_euclid(steps.len() as i64) as usize])
            }
            PatternKind::Euclidean {
                pulses,
                steps,
                rotation,
            } => PatternValue::Rhythm(crate::mini::euclidean_hit(*pulses, *steps, *rotation, time)),
            PatternKind::Values { .. } | PatternKind::SeededValues { .. } => {
                PatternValue::Value(self.value_inner(id, time as f64)?)
            }
            PatternKind::Mini { .. }
            | PatternKind::Swing { .. }
            | PatternKind::Ratchet { .. }
            | PatternKind::Arp { .. }
            | PatternKind::RangeFold { .. }
            | PatternKind::Shape { .. } => {
                let mut buf = Vec::with_capacity(2);
                self.evaluate_notes_events_depth(ctx, id, time, depth, &mut buf)?;
                PatternValue::Notes(earliest_step(buf))
            }
            PatternKind::TimeScale { source, num, den } => match self.pattern_type(*source)? {
                PatternType::Rhythm => {
                    // Match `Notes` `TimeScale` onset-interval semantics `[time * rate, (time + 1) * rate)`.
                    let n = i128::from((*num).max(1));
                    let d = i128::from((*den).max(1));
                    let t = i128::from(time);
                    let first = (t * n + d - 1).div_euclid(d) as i64;
                    let last = ((t + 1) * n - 1).div_euclid(d) as i64;
                    let mut active = false;
                    for st in first..=last {
                        if self
                            .evaluate_memoized(ctx, *source, st, depth + 1, memo)?
                            .active()
                        {
                            active = true;
                            break;
                        }
                    }
                    PatternValue::Rhythm(active)
                }
                PatternType::Values(_) => PatternValue::Value(self.value_inner(id, time as f64)?),
                PatternType::Notes => {
                    let mut buf = Vec::with_capacity(2);
                    self.evaluate_notes_events_depth(ctx, id, time, depth, &mut buf)?;
                    PatternValue::Notes(earliest_step(buf))
                }
            },
            PatternKind::Shift { source, steps } => {
                let shifted = time - i64::from(*steps);
                self.evaluate_memoized(ctx, *source, shifted, depth + 1, memo)?
            }
            PatternKind::Reverse { source } => {
                if self.pattern_type(*source)? == PatternType::Notes {
                    let mut buf = Vec::with_capacity(2);
                    self.evaluate_notes_events_depth(ctx, id, time, depth, &mut buf)?;
                    PatternValue::Notes(earliest_step(buf))
                } else {
                    let period = self.pattern_period(*source)? as i64;
                    let cycle = time.div_euclid(period);
                    let idx = time.rem_euclid(period);
                    let rev = cycle * period + (period - 1 - idx);
                    self.evaluate_memoized(ctx, *source, rev, depth + 1, memo)?
                }
            }
            PatternKind::Chance {
                source,
                probability,
                seed,
            } => {
                let keep = crate::evaluate::det_hash(*seed, id, time, 0) < *probability;
                match self.evaluate_memoized(ctx, *source, time, depth + 1, memo)? {
                    PatternValue::Notes(mut s) => {
                        s.active &= keep;
                        PatternValue::Notes(s)
                    }
                    PatternValue::Rhythm(b) => PatternValue::Rhythm(b && keep),
                    other => other,
                }
            }
            PatternKind::Every {
                interval,
                base,
                alt,
            } => {
                let target = self.resolve_every_target(*interval, *base, *alt, time)?;
                self.evaluate_memoized(ctx, target, time, depth + 1, memo)?
            }
            PatternKind::Concat { parts } => {
                let (chosen, rem) = self.resolve_concat_step(parts, time)?;
                self.evaluate_memoized(ctx, chosen, rem, depth + 1, memo)?
            }
            PatternKind::Stack { parts } => {
                if self.pattern_type(parts[0])? == PatternType::Rhythm {
                    let mut any = false;
                    for &part in parts {
                        if self
                            .evaluate_memoized(ctx, part, time, depth + 1, memo)?
                            .active()
                        {
                            any = true;
                            break;
                        }
                    }
                    PatternValue::Rhythm(any)
                } else {
                    let mut buf = Vec::with_capacity(4);
                    self.evaluate_notes_events_depth(ctx, id, time, depth, &mut buf)?;
                    PatternValue::Notes(earliest_step(buf))
                }
            }
            PatternKind::AddDegrees { notes, values } => {
                let PatternValue::Notes(mut step) =
                    self.evaluate_memoized(ctx, *notes, time, depth + 1, memo)?
                else {
                    bail!("Degree-add source is not Notes")
                };
                let offset = self.value_inner(*values, time as f64)?.round() as i16;
                shift_degrees(&mut step, offset);
                PatternValue::Notes(step)
            }
            PatternKind::Mask { notes, rhythm } => {
                let PatternValue::Notes(mut step) =
                    self.evaluate_memoized(ctx, *notes, time, depth + 1, memo)?
                else {
                    bail!("Mask source is not Notes")
                };
                step.active &= self
                    .evaluate_memoized(ctx, *rhythm, time, depth + 1, memo)?
                    .active();
                PatternValue::Notes(step)
            }
            PatternKind::Transpose { source, semitones } => {
                let PatternValue::Notes(mut step) =
                    self.evaluate_memoized(ctx, *source, time, depth + 1, memo)?
                else {
                    bail!("Transpose source is not Notes")
                };
                self.transpose_step(ctx, &mut step, *semitones);
                PatternValue::Notes(step)
            }
            PatternKind::NotesFromValues {
                values,
                rhythm,
                degree_offset,
                velocity,
                gate,
            } => {
                let degree = (self.value_inner(*values, time as f64)?.round() as i32
                    + i32::from(*degree_offset)
                    + 1)
                .clamp(i32::from(music::MIN_DEGREE), i32::from(music::MAX_DEGREE))
                    as i16;
                let mut step = Step {
                    active: self
                        .evaluate_memoized(ctx, *rhythm, time, depth + 1, memo)?
                        .active(),
                    pitch: music::Pitch::degree(degree),
                    velocity: *velocity,
                    gate: *gate,
                    ..Step::default()
                };
                shift_degrees(&mut step, ctx.harmony);
                PatternValue::Notes(step)
            }
        };
        memo.insert((id, time), value.clone());
        Ok(value)
    }
    pub fn value_at(&self, id: Id, time: f64) -> Result<f32> {
        ensure!(time.is_finite(), "Value-query time must be finite");
        ensure!(
            matches!(self.pattern_type(id)?, PatternType::Values(_)),
            "Expected a value pattern"
        );
        self.value_inner(id, time)
    }
    pub(crate) fn value_inner(&self, id: Id, time: f64) -> Result<f32> {
        let p = self.pattern(id).context("Value source is missing")?;
        match &p.kind {
            PatternKind::Values {
                period,
                mode,
                points,
                ..
            } => eval_value_points(*period, *mode, points, time).context("Value pattern is empty"),
            PatternKind::SeededValues {
                unit,
                period,
                seed,
                min,
                max,
            } => {
                ensure!(*period > 0, "Seed period is zero");
                let index = time.floor().rem_euclid(f64::from(*period)) as u64;
                let v = crate::evaluate::splitmix64(
                    seed.wrapping_add(index.wrapping_mul(crate::evaluate::GOLDEN_RATIO_64)),
                );
                let value = *min + (*max - *min) * ((v >> 40) as f32 / 16_777_215.0);
                Ok(if *unit == ValueUnit::Degrees {
                    value.round()
                } else {
                    value
                })
            }
            PatternKind::Shift { source, steps } => {
                self.value_inner(*source, time - f64::from(*steps))
            }
            PatternKind::TimeScale { source, num, den } => {
                let rate = f64::from((*num).max(1)) / f64::from((*den).max(1));
                self.value_inner(*source, time * rate)
            }
            PatternKind::Reverse { source } => {
                let period = self.pattern_period(*source)? as f64;
                let cycle = (time / period).floor();
                let idx = time.rem_euclid(period);
                let rev_in_period = if self.value_mode(*source)? == ValueMode::Ramp {
                    // Continuous period involution: exact on integers `[0..P) -> [P-1..0]`
                    // and smooth across fractional sub-steps without clamping the final step.
                    (period - 1.0 - idx).rem_euclid(period)
                } else {
                    // Step-held / seeded values: reflect step slot while keeping fractional
                    // position inside that reversed step `[rev_step, rev_step + 1)`.
                    let step = idx.floor();
                    let frac = idx - step;
                    (period - 1.0 - step).rem_euclid(period) + frac
                };
                self.value_inner(*source, cycle * period + rev_in_period)
            }
            PatternKind::Every {
                interval,
                base,
                alt,
            } => {
                let target =
                    self.resolve_every_target(*interval, *base, *alt, time.floor() as i64)?;
                self.value_inner(target, time)
            }
            PatternKind::Concat { parts } => {
                let (chosen, rem) = self.resolve_concat_time(parts, time)?;
                self.value_inner(chosen, rem)
            }
            _ => bail!("Expected a value pattern"),
        }
    }
    pub fn preview(&self, id: Id, start: i64, count: usize) -> Result<Vec<PreviewStep>> {
        ensure!(
            count <= MAX_LITERAL_STEPS,
            "Preview range exceeds {MAX_LITERAL_STEPS} steps"
        );
        self.pattern_type(id)?;
        (0..count)
            .map(|i| {
                let time = start
                    .checked_add(i as i64)
                    .context("Preview clock overflow")?;
                Ok(PreviewStep {
                    time,
                    value: self.evaluate_inner(&self.definition_context(), id, time, 0)?,
                })
            })
            .collect()
    }
    pub fn preview_note_steps(&self, id: Id, start: i64, count: usize) -> Result<Vec<Step>> {
        ensure!(
            self.pattern_type(id)? == PatternType::Notes,
            "Expected Notes material"
        );
        self.preview(id, start, count)?
            .into_iter()
            .map(|p| match p.value {
                PatternValue::Notes(step) => Ok(step),
                _ => bail!("Expected Notes"),
            })
            .collect()
    }
    pub fn resolve_placement(&self, id: Id, local_step: u32) -> Result<PlacementSample> {
        self.resolve_placement_with_flags(id, local_step, &LiveFlags::default())
    }
    pub fn resolve_placement_with_flags(
        &self,
        id: Id,
        local_step: u32,
        flags: &LiveFlags,
    ) -> Result<PlacementSample> {
        let (lane, place) = self.placement(id).context("Placement does not exist")?;
        let part = self.part(place.part).context("Part is missing")?;
        ensure!(
            self.pattern_type(part.pattern)? == PatternType::Notes,
            "Part source is not Notes"
        );
        self.sample_placement(lane, place, part, local_step, flags)
    }
    fn sample_placement(
        &self,
        lane: &Lane,
        place: &Placement,
        part: &Part,
        local_step: u32,
        flags: &LiveFlags,
    ) -> Result<PlacementSample> {
        ensure!(
            local_step < place.length_steps,
            "Step is outside this placement"
        );
        let song_step_i64 = i64::from(place.start_step) + i64::from(local_step);
        let song_step = u32::try_from(song_step_i64)
            .ok()
            .context("Placement step falls outside song clock")?;
        let pattern_time = place.pattern_time(song_step_i64);
        let ctx = self.context_at(u64::from(song_step), self.inheritance(part.pattern));
        let local = place.exceptions.iter().find(|o| o.step == local_step);
        let mut value = if let Some(local) = local {
            let mut written = local.value.clone();
            shift_degrees(&mut written, ctx.harmony);
            written
        } else {
            match self.evaluate_inner(&ctx, part.pattern, pattern_time, 0)? {
                PatternValue::Notes(step) => step,
                _ => bail!("Part source is not Notes"),
            }
        };
        self.interpret(&ctx, part, &mut value);
        let eligible = value.active && flags.lane_enabled(lane.id);
        Ok(PlacementSample {
            lane: lane.id,
            placement: place.id,
            part: part.id,
            instrument: part.instrument,
            song_step,
            pattern_time,
            value,
            eligible,
            local_exception: local.is_some(),
        })
    }
    pub(super) fn resolve_every_target(
        &self,
        interval: u16,
        base: Id,
        alt: Id,
        step_time: i64,
    ) -> Result<Id> {
        let period = self.pattern_period(base)? as i64;
        let cycle = step_time.div_euclid(period);
        let iv = i64::from(interval.max(1));
        Ok(if cycle.rem_euclid(iv) == iv - 1 {
            alt
        } else {
            base
        })
    }

    pub(super) fn resolve_concat_step(&self, parts: &[Id], time: i64) -> Result<(Id, i64)> {
        let mut periods = Vec::with_capacity(parts.len());
        let mut total = 0i64;
        for &part in parts {
            let p = self.pattern_period(part)? as i64;
            periods.push(p);
            total += p;
        }
        let mut rem = time.rem_euclid(total.max(1));
        for (&part, &p) in parts.iter().zip(&periods) {
            if rem < p {
                return Ok((part, rem));
            }
            rem -= p;
        }
        Ok((parts[0], rem))
    }

    fn resolve_concat_time(&self, parts: &[Id], time: f64) -> Result<(Id, f64)> {
        let mut periods = Vec::with_capacity(parts.len());
        let mut total = 0.0_f64;
        for &part in parts {
            let p = self.pattern_period(part)? as f64;
            periods.push(p);
            total += p;
        }
        let mut rem = time.rem_euclid(total.max(1.0));
        for (&part, &p) in parts.iter().zip(&periods) {
            if rem < p {
                return Ok((part, rem));
            }
            rem -= p;
        }
        Ok((parts[0], rem))
    }

    /// Extract a literal `Rhythm` pattern from a `Notes` pattern (literal or derived).
    ///
    /// For literal `Notes`, preserves every written active step; for derived or `Mini`
    /// `Notes`, evaluates one editor period in the definition context and marks any step
    /// that emits at least one active note.
    pub fn extract_rhythm(&self, source: Id, id: Id, name: String) -> Result<Pattern> {
        let pat = self.pattern(source).context("Pattern missing")?;
        ensure!(
            self.pattern_type(source)? == PatternType::Notes,
            "Extract rhythm requires a Notes pattern"
        );
        let steps: Vec<bool> = match &pat.kind {
            PatternKind::Notes { steps } => steps.iter().map(|s| s.active).collect(),
            _ => {
                let len = self.editor_period(source)?;
                ensure!(
                    (1..=MAX_LITERAL_STEPS).contains(&len),
                    "Pattern period exceeds {MAX_LITERAL_STEPS} steps"
                );
                let ctx = self.definition_context();
                let mut buf = Vec::with_capacity(4);
                let mut hits = Vec::with_capacity(len);
                for t in 0..len {
                    buf.clear();
                    self.evaluate_notes_events_into(&ctx, source, t as i64, &mut buf)?;
                    hits.push(buf.iter().any(|ev| ev.step.active));
                }
                hits
            }
        };
        Ok(Pattern {
            id,
            name: name.trim().into(),
            kind: PatternKind::Rhythm { steps },
        })
    }

    /// Extract a literal `Values(Degrees)` (`Hold`) melodic contour from a `Notes` pattern
    /// (literal or derived).
    ///
    /// Degree pitches map directly to 0-based degree offsets (`degree - 1`), and fixed MIDI
    /// pitches map to their nearest scale degree in the project key, so pairing the extracted
    /// contour with `extract_rhythm` via `NotesFromValues` round-trips cleanly. Consecutive
    /// identical degree values are collapsed into hold breakpoints.
    pub fn extract_contour(&self, source: Id, id: Id, name: String) -> Result<Pattern> {
        let pat = self.pattern(source).context("Pattern missing")?;
        ensure!(
            self.pattern_type(source)? == PatternType::Notes,
            "Extract contour requires a Notes pattern"
        );
        let pitch_offset = |pitch: music::Pitch| -> f32 {
            let degree = match pitch {
                music::Pitch::Degree { degree, .. } => degree,
                music::Pitch::Midi(midi) => self.midi_to_degree(midi).0,
            };
            (i32::from(degree) - 1).clamp(-63, 63) as f32
        };
        let mut points: Vec<ValuePoint> = Vec::new();
        let period = match &pat.kind {
            PatternKind::Notes { steps } => {
                for (i, step) in steps.iter().enumerate() {
                    if step.active {
                        let val = pitch_offset(step.pitch);
                        if points.last().is_none_or(|prev| prev.value != val) {
                            points.push(ValuePoint {
                                step: i as u32,
                                value: val,
                            });
                        }
                    }
                }
                steps.len() as u32
            }
            _ => {
                let len = self.editor_period(source)?;
                ensure!(
                    (1..=MAX_LITERAL_STEPS).contains(&len),
                    "Pattern period exceeds {MAX_LITERAL_STEPS} steps"
                );
                let ctx = self.definition_context();
                let mut buf = Vec::with_capacity(4);
                for t in 0..len {
                    buf.clear();
                    self.evaluate_notes_events_into(&ctx, source, t as i64, &mut buf)?;
                    if let Some(ev) = buf
                        .iter()
                        .filter(|ev| ev.step.active)
                        .min_by(|a, b| a.offset.total_cmp(&b.offset))
                    {
                        let val = pitch_offset(ev.step.pitch);
                        if points.last().is_none_or(|prev| prev.value != val) {
                            points.push(ValuePoint {
                                step: t as u32,
                                value: val,
                            });
                        }
                    }
                }
                len as u32
            }
        };
        if points.is_empty() {
            points.push(ValuePoint {
                step: 0,
                value: 0.0,
            });
        }
        Ok(Pattern {
            id,
            name: name.trim().into(),
            kind: PatternKind::Values {
                unit: ValueUnit::Degrees,
                period,
                mode: ValueMode::Hold,
                points,
            },
        })
    }

    pub fn pitch_midi(&self, degree: i16, accidental: i8, semitones: i32) -> u8 {
        music::pitch_midi(self.root_midi, &self.scale, degree, accidental, semitones)
    }
    pub fn midi_to_degree(&self, midi: u8) -> (i16, i8) {
        music::midi_to_degree(self.root_midi, &self.scale, midi, 0)
    }
    /// The MIDI note `pitch` sounds in the project key.
    pub fn midi_of(&self, pitch: music::Pitch) -> u8 {
        pitch.midi(self.root_midi, &self.scale)
    }
    pub(super) fn transpose_step(&self, ctx: &EvalContext<'_>, step: &mut Step, semitones: i16) {
        if semitones == 0 {
            return;
        }
        let moved =
            |pitch: music::Pitch| pitch.transposed(i32::from(semitones), ctx.root_midi, ctx.scale);
        step.pitch = moved(step.pitch);
        for tone in &mut step.chord {
            tone.pitch = moved(tone.pitch);
        }
    }
}

pub(super) fn shift_degrees(step: &mut Step, offset: i16) {
    step.pitch = step.pitch.shifted_degrees(offset);
    for tone in &mut step.chord {
        tone.pitch = tone.pitch.shifted_degrees(offset);
    }
}
