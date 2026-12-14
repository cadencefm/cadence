//! Sub-step multi-event (`EvaluatedEvent`) and rhythm-offset node evaluation.

use cadence_music::event::NoteGate;
use cadence_music::event::Velocity;
use crate::evaluate::EvaluatedEvent;
use cadence_music::event::NoteEvent;
use anyhow::{bail, ensure, Context, Result};
use cadence_model::params::NodeParam;
use cadence_model::material::ARP_RATE;
use cadence_model::material::ArpMode;
use crate::evaluator::EvalContext;
use crate::evaluator::EvalMemo;
use crate::evaluator::Evaluator;
use cadence_model::material::Id;
use cadence_model::material::MAX_DEPTH;
use cadence_model::material::NodeBody;
use cadence_model::material::NodeType;
use cadence_model::material::Project;
use cadence_model::material::RATCHET_COUNT;
use cadence_model::material::SWING_AMOUNT;
use cadence_model::material::TransformOp;
use cadence_model::material::VELOCITY_SCALE;
use crate::evaluator::reverse_step_pair_i64;
use crate::evaluator::shift_degrees;
use crate::evaluator::timescale_window;

pub(super) struct ArpTone {
    pub(super) source_step: i64,
    pitch: cadence_music::event::Pitch,
    velocity: Velocity,
    controls: Vec<(String, f32)>,
}

/// When a `Swing` or `Ratchet` transform carries an event from `prev_ctx` (`song_step - 1`)
/// across a key boundary into `ctx` (`song_step`), freeze any unresolved scale-degree pitches
/// against `prev_ctx`'s key so downstream compilation does not re-interpret them in `ctx`'s key.
fn bake_carryover_key_if_changed(
    prev_ctx: &EvalContext<'_>,
    ctx: &EvalContext<'_>,
    event: &mut NoteEvent,
) {
    if prev_ctx.root_midi == ctx.root_midi && prev_ctx.scale == ctx.scale {
        return;
    }
    if matches!(event.pitch, cadence_music::event::Pitch::Degree { .. }) {
        event.pitch = cadence_music::event::Pitch::Midi(prev_ctx.midi_of(event.pitch));
    }
    for tone in event.chord_tones_mut() {
        if matches!(tone.pitch, cadence_music::event::Pitch::Degree { .. }) {
            tone.pitch = cadence_music::event::Pitch::Midi(prev_ctx.midi_of(tone.pitch));
        }
    }
}

impl Evaluator<'_> {
    pub(crate) fn evaluate_notes_events_into(
        &self,
        ctx: &EvalContext<'_>,
        id: Id,
        time: i64,
        out: &mut Vec<EvaluatedEvent>,
    ) -> Result<()> {
        let mut memo = EvalMemo::default();
        self.evaluate_notes_events_memoized(ctx, id, time, 0, &mut memo, out)
    }

    /// Expand authored `NoteEvent`s belonging to a single step slot (optionally filtered to
    /// `only_step`), applying pass condition (optional), deterministic probability hash,
    /// inherited harmony, and `retrigger > 1` evenly spaced sub-slot repeats.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn expand_slot_events(
        &self,
        ctx: &EvalContext<'_>,
        source_id: Id,
        time: i64,
        period: i64,
        events: &[NoteEvent],
        only_step: Option<u32>,
        check_condition: bool,
        out: &mut Vec<EvaluatedEvent>,
    ) {
        let mut sorted: Vec<&NoteEvent> = match only_step {
            Some(step) => events.iter().filter(|ev| ev.step == step).collect(),
            None => events.iter().collect(),
        };
        if sorted.is_empty() {
            return;
        }
        if sorted.len() > 1 {
            sorted.sort_by(|a, b| a.offset().total_cmp(&b.offset()));
        }
        let cycle = time.div_euclid(period.max(1));
        for (idx, ev) in sorted.iter().enumerate() {
            if check_condition && !ev.condition.is_always() {
                let every = i64::from(ev.condition.every());
                let turn = i64::from(ev.condition.turn() - 1);
                if cycle.rem_euclid(every) != turn {
                    continue;
                }
            }
            let prob = ev.probability();
            if prob < 1.0
                && (prob <= 0.0
                    || crate::evaluate::det_hash(0, source_id, time, idx as u32) >= prob)
            {
                continue;
            }
            let mut base = (*ev).clone();
            base.clear_triggers();
            shift_degrees(&mut base, ctx.harmony);

            let n = ev.retrigger();
            if n <= 1 {
                let offset = ev.offset();
                base.set_offset_clamped(offset);
                out.push(EvaluatedEvent {
                    offset,
                    event: base,
                    controls: Vec::new(),
                });
            } else {
                let ev_offset = ev.offset();
                let next_offset = sorted[idx + 1..]
                    .iter()
                    .find(|other| other.offset() > ev_offset + 1e-6)
                    .map_or(1.0_f32, |other| other.offset());
                let span = (next_offset - ev_offset).max(1e-4);
                let step_span = span / f32::from(n);
                let gate_div = f32::from(n);
                for k in 0..n {
                    let offset = (ev_offset + f32::from(k) * step_span).clamp(0.0, 0.9999);
                    let mut hit = base.clone();
                    hit.set_offset_clamped(offset);
                    hit.gate = NoteGate::clamped(hit.gate.as_f32() / gate_div);
                    for tone in hit.chord_tones_mut() {
                        tone.gate = NoteGate::clamped(tone.gate.as_f32() / gate_div);
                    }
                    out.push(EvaluatedEvent {
                        offset,
                        event: hit,
                        controls: Vec::new(),
                    });
                }
            }
        }
    }

    fn evaluate_rhythm_offsets_memoized(
        &self,
        ctx: &EvalContext<'_>,
        id: Id,
        time: i64,
        depth: usize,
        memo: &mut EvalMemo,
        out: &mut Vec<f32>,
    ) -> Result<()> {
        ensure!(depth < MAX_DEPTH, "Node depth exceeds {MAX_DEPTH}");
        let (id, _) = self.project.resolve_node_override(ctx.override_scope, id);
        let key = (id, time, ctx.song_step, ctx.override_scope);
        if let Some(cached) = memo.rhythm_offsets.get(&key) {
            out.extend_from_slice(cached);
            return Ok(());
        }
        let start = out.len();
        self.evaluate_rhythm_offsets_uncached(ctx, id, time, depth, memo, out)?;
        if depth > 0 {
            memo.rhythm_offsets.insert(key, out[start..].to_vec());
        }
        Ok(())
    }

    fn evaluate_rhythm_offsets_uncached(
        &self,
        ctx: &EvalContext<'_>,
        id: Id,
        time: i64,
        depth: usize,
        memo: &mut EvalMemo,
        out: &mut Vec<f32>,
    ) -> Result<()> {
        let node = self
            .project.node(id)
            .with_context(|| format!("Missing node {id}"))?;
        if self.cached_node_type(ctx.override_scope, id, memo)? == NodeType::Notes {
            let mut tmp = Vec::with_capacity(4);
            self.evaluate_notes_events_memoized(ctx, id, time, depth, memo, &mut tmp)?;
            for ev in tmp {
                out.push(ev.offset);
            }
            return Ok(());
        }
        match &node.body {
            NodeBody::Rhythm { .. } | NodeBody::Euclidean { .. } => {
                if self.evaluate_memoized(ctx, id, time, depth, memo)?.active() {
                    out.push(0.0);
                }
            }
            NodeBody::Apply {
                op,
                bypassed,
                main,
                side,
            } => {
                if *bypassed && op.can_bypass() {
                    return self.evaluate_rhythm_offsets_memoized(
                        ctx,
                        *main,
                        time,
                        depth + 1,
                        memo,
                        out,
                    );
                }
                match op {
                    TransformOp::TimeScale { num, den } => {
                        let (rate, src_start, src_end, first_step, last_step) =
                            timescale_window(time, *num, *den);
                        let mut tmp = Vec::with_capacity(4);
                        for st in first_step..=last_step {
                            tmp.clear();
                            self.evaluate_rhythm_offsets_memoized(
                                ctx,
                                *main,
                                st,
                                depth + 1,
                                memo,
                                &mut tmp,
                            )?;
                            for off in tmp.drain(..) {
                                let exact_src = st as f64 + f64::from(off);
                                if crate::evaluator::in_timescale_window(exact_src, src_start, src_end) {
                                    let new_off =
                                        ((exact_src - src_start) / rate).clamp(0.0, 0.9999) as f32;
                                    out.push(new_off);
                                }
                            }
                        }
                    }
                    TransformOp::Shift { steps } => {
                        let s = self
                            .effective_node_param(ctx, id, NodeParam::ShiftSteps, *steps as f32)
                            .round() as i32;
                        self.evaluate_rhythm_offsets_memoized(
                            ctx,
                            *main,
                            time - i64::from(s),
                            depth + 1,
                            memo,
                            out,
                        )?;
                    }
                    TransformOp::Reverse => {
                        let period = self.cached_node_period(ctx.override_scope, *main, memo)?;
                        let (rev_zero, rev_frac) = reverse_step_pair_i64(time, period);
                        let mut tmp = Vec::with_capacity(4);
                        if rev_zero == rev_frac {
                            self.evaluate_rhythm_offsets_memoized(
                                ctx,
                                *main,
                                rev_zero,
                                depth + 1,
                                memo,
                                &mut tmp,
                            )?;
                            for off in tmp {
                                out.push(if off <= 1e-6 {
                                    0.0
                                } else {
                                    (1.0 - off).clamp(0.0, 0.9999)
                                });
                            }
                        } else {
                            self.evaluate_rhythm_offsets_memoized(
                                ctx,
                                *main,
                                rev_zero,
                                depth + 1,
                                memo,
                                &mut tmp,
                            )?;
                            for off in tmp.drain(..) {
                                if off <= 1e-6 {
                                    out.push(0.0);
                                }
                            }
                            self.evaluate_rhythm_offsets_memoized(
                                ctx,
                                *main,
                                rev_frac,
                                depth + 1,
                                memo,
                                &mut tmp,
                            )?;
                            for off in tmp.drain(..) {
                                if off > 1e-6 {
                                    out.push((1.0 - off).clamp(0.0, 0.9999));
                                }
                            }
                        }
                    }
                    TransformOp::Chance { probability, seed } => {
                        let prob = self
                            .effective_node_param(ctx, id, NodeParam::ChanceProb, *probability)
                            .clamp(0.0, 1.0);
                        let mut tmp = Vec::with_capacity(4);
                        self.evaluate_rhythm_offsets_memoized(
                            ctx,
                            *main,
                            time,
                            depth + 1,
                            memo,
                            &mut tmp,
                        )?;
                        tmp.sort_by(f32::total_cmp);
                        for (i, off) in tmp.into_iter().enumerate() {
                            if crate::evaluate::det_hash(*seed, id, time, i as u32) < prob {
                                out.push(off);
                            }
                        }
                    }
                    TransformOp::Every { interval } => {
                        let alt = *side
                            .first()
                            .context("Every transform requires an alternative side node")?;
                        let target = self.resolve_every_target_memoized(
                            ctx.override_scope,
                            *interval,
                            *main,
                            alt,
                            time,
                            memo,
                        )?;
                        self.evaluate_rhythm_offsets_memoized(
                            ctx,
                            target,
                            time,
                            depth + 1,
                            memo,
                            out,
                        )?;
                    }
                    TransformOp::Concat => {
                        let (chosen, rem) = self.resolve_concat_step_memoized(
                            ctx.override_scope,
                            *main,
                            side,
                            time,
                            memo,
                        )?;
                        self.evaluate_rhythm_offsets_memoized(
                            ctx,
                            chosen,
                            rem,
                            depth + 1,
                            memo,
                            out,
                        )?;
                    }
                    TransformOp::Stack => {
                        for input in std::iter::once(*main).chain(side.iter().copied()) {
                            self.evaluate_rhythm_offsets_memoized(
                                ctx,
                                input,
                                time,
                                depth + 1,
                                memo,
                                out,
                            )?;
                        }
                    }
                    _ => bail!("Expected Rhythm or Notes source"),
                }
            }
            _ => bail!("Expected Rhythm or Notes source"),
        }
        Ok(())
    }

    pub(super) fn evaluate_notes_events_memoized(
        &self,
        ctx: &EvalContext<'_>,
        id: Id,
        time: i64,
        depth: usize,
        memo: &mut EvalMemo,
        out: &mut Vec<EvaluatedEvent>,
    ) -> Result<()> {
        ensure!(depth < MAX_DEPTH, "Node depth exceeds {MAX_DEPTH}");
        let (id, _) = self.project.resolve_node_override(ctx.override_scope, id);
        let key = (id, time, ctx.song_step, ctx.override_scope);
        if let Some(cached) = memo.notes.get(&key) {
            out.extend(cached.iter().cloned());
            return Ok(());
        }
        let start = out.len();
        self.evaluate_notes_events_uncached(ctx, id, time, depth, memo, out)?;
        if depth > 0 {
            memo.notes.insert(key, out[start..].to_vec());
        }
        Ok(())
    }

    /// Resolve the actual held tone for every tick. Playback and inspection
    /// must agree about octave collisions, tick order, rate and random seeds.
    pub(super) fn visit_arp_tones(
        &self,
        ctx: &EvalContext<'_>,
        node: &super::Node,
        time: i64,
        depth: usize,
        memo: &mut EvalMemo,
        mut visit: impl FnMut(&ArpTone, f32, f32),
    ) -> Result<()> {
        let id = node.id;
        let NodeBody::Apply {
            op: TransformOp::Arp { mode, rate },
            main,
            ..
        } = &node.body
        else {
            bail!("Expected an arpeggiator")
        };
        let period = self.cached_node_period(ctx.override_scope, *main, memo)? as i64;
        let mut pitches: Vec<ArpTone> = Vec::new();
        let mut probe = Vec::with_capacity(4);
        for back in 0..period.min(NoteGate::MAX.as_f32() as i64 + 1) {
            probe.clear();
            self.evaluate_notes_events_memoized(
                ctx,
                *main,
                time - back,
                depth + 1,
                memo,
                &mut probe,
            )?;
            for ev in &probe {
                let held = back == 0 || (ev.offset + ev.event.gate.as_f32()) > back as f32;
                if held {
                    pitches.push(ArpTone {
                        source_step: time - back,
                        pitch: ev.event.pitch,
                        velocity: ev.event.velocity,
                        controls: ev.controls.clone(),
                    });
                }
                for t in ev.event.chord() {
                    if back == 0 || (ev.offset + t.gate.as_f32()) > back as f32 {
                        pitches.push(ArpTone {
                            source_step: time - back,
                            pitch: t.pitch,
                            velocity: t.velocity,
                            controls: ev.controls.clone(),
                        });
                    }
                }
            }
        }
        if pitches.is_empty() {
            return Ok(());
        }
        pitches.sort_by_key(|tone| ctx.midi_of(tone.pitch));
        pitches.dedup_by_key(|tone| ctx.midi_of(tone.pitch));
        let r = (self
            .effective_node_param(ctx, id, NodeParam::ArpRate, f32::from(*rate))
            .round() as i32)
            .clamp(i32::from(*ARP_RATE.start()), i32::from(*ARP_RATE.end())) as u8;
        let sub_span = 1.0 / f32::from(r);
        let len = pitches.len();
        for k in 0..r {
            let tick = time * i64::from(r) + i64::from(k);
            let idx = match mode {
                ArpMode::Up => tick.rem_euclid(len as i64) as usize,
                ArpMode::Down => (len - 1) - (tick.rem_euclid(len as i64) as usize),
                ArpMode::UpDown => {
                    if len <= 1 {
                        0
                    } else {
                        let cycle = (2 * len - 2) as i64;
                        let p = tick.rem_euclid(cycle) as usize;
                        if p < len {
                            p
                        } else {
                            2 * len - 2 - p
                        }
                    }
                }
                ArpMode::Random => {
                    let h = crate::evaluate::det_hash(0x4152_5021, id, tick, 0);
                    ((h * len as f32) as usize).min(len - 1)
                }
            };
            let tone = &pitches[idx];
            let off = (f32::from(k) * sub_span).clamp(0.0, 0.9999);
            visit(tone, off, sub_span);
        }
        Ok(())
    }

    fn evaluate_notes_events_uncached(
        &self,
        ctx: &EvalContext<'_>,
        id: Id,
        time: i64,
        depth: usize,
        memo: &mut EvalMemo,
        out: &mut Vec<EvaluatedEvent>,
    ) -> Result<()> {
        let node = self
            .project.node(id)
            .with_context(|| format!("Missing node {id}"))?;
        match &node.body {
            NodeBody::Notes {
                length_steps,
                events,
            } => {
                ensure!(*length_steps > 0, "Empty note source");
                let period = i64::from(*length_steps);
                let step = time.rem_euclid(period) as u32;
                self.expand_slot_events(ctx, id, time, period, events, Some(step), true, out);
            }
            NodeBody::Variation { base, changes } => {
                let base_period = self.cached_node_period(ctx.override_scope, *base, memo)? as i64;
                let step = time.rem_euclid(base_period) as u32;
                if let Some(change) = changes.iter().find(|c| c.step == step) {
                    self.expand_slot_events(
                        ctx,
                        id,
                        time,
                        base_period,
                        &change.events,
                        None,
                        true,
                        out,
                    );
                } else {
                    self.evaluate_notes_events_memoized(ctx, *base, time, depth + 1, memo, out)?;
                }
            }
            NodeBody::Apply {
                op,
                bypassed,
                main,
                side,
            } => {
                if *bypassed && op.can_bypass() {
                    return self.evaluate_notes_events_memoized(
                        ctx,
                        *main,
                        time,
                        depth + 1,
                        memo,
                        out,
                    );
                }
                match op {
                    TransformOp::Follow => {
                        let values = *side
                            .first()
                            .context("Follow transform requires a degree curve side node")?;
                        let start = out.len();
                        self.evaluate_notes_events_memoized(
                            ctx,
                            *main,
                            time,
                            depth + 1,
                            memo,
                            out,
                        )?;
                        for ev in &mut out[start..] {
                            let offset = self
                                .value_inner_in(
                                    values,
                                    time as f64 + f64::from(ev.offset),
                                    ctx.song_step,
                                    ctx.override_scope,
                                    ctx.live_values,
                                )?
                                .round() as i16;
                            shift_degrees(&mut ev.event, offset);
                        }
                    }
                    TransformOp::Mask => {
                        let mask = *side
                            .first()
                            .context("Mask transform requires a Rhythm or Notes side node")?;
                        let active = self
                            .evaluate_memoized(ctx, mask, time, depth + 1, memo)?
                            .active();
                        if active {
                            self.evaluate_notes_events_memoized(
                                ctx,
                                *main,
                                time,
                                depth + 1,
                                memo,
                                out,
                            )?;
                        }
                    }
                    TransformOp::Transpose { semitones } => {
                        let semi = self
                            .effective_node_param(
                                ctx,
                                id,
                                NodeParam::Transpose,
                                f32::from(*semitones),
                            )
                            .round() as i16;
                        let start = out.len();
                        self.evaluate_notes_events_memoized(
                            ctx,
                            *main,
                            time,
                            depth + 1,
                            memo,
                            out,
                        )?;
                        for ev in &mut out[start..] {
                            self.transpose_event(ctx, &mut ev.event, semi);
                        }
                    }
                    TransformOp::Velocity { scale } => {
                        let factor = self
                            .effective_node_param(ctx, id, NodeParam::Velocity, *scale)
                            .clamp(*VELOCITY_SCALE.start(), *VELOCITY_SCALE.end());
                        let start = out.len();
                        self.evaluate_notes_events_memoized(
                            ctx,
                            *main,
                            time,
                            depth + 1,
                            memo,
                            out,
                        )?;
                        for ev in &mut out[start..] {
                            ev.event.velocity = ev.event.velocity.scaled(factor);
                            for tone in ev.event.chord_tones_mut() {
                                tone.velocity = tone.velocity.scaled(factor);
                            }
                        }
                    }
                    TransformOp::Shape => {
                        let velocity = *side
                            .first()
                            .context("Shape transform requires a velocity curve side node")?;
                        let gate = side.get(1).copied();
                        let start = out.len();
                        self.evaluate_notes_events_memoized(
                            ctx,
                            *main,
                            time,
                            depth + 1,
                            memo,
                            out,
                        )?;
                        for ev in &mut out[start..] {
                            let t = time as f64 + f64::from(ev.offset);
                            let v = self
                                .value_inner_in(
                                    velocity,
                                    t,
                                    ctx.song_step,
                                    ctx.override_scope,
                                    ctx.live_values,
                                )?
                                .clamp(0.0, 1.0);
                            ev.event.velocity =
                                Velocity::clamped((ev.event.velocity.as_f32() * v).max(0.01));
                            for tone in ev.event.chord_tones_mut() {
                                tone.velocity =
                                    Velocity::clamped((tone.velocity.as_f32() * v).max(0.01));
                            }
                            if let Some(g_id) = gate {
                                let g = self
                                    .value_inner_in(
                                        g_id,
                                        t,
                                        ctx.song_step,
                                        ctx.override_scope,
                                        ctx.live_values,
                                    )?
                                    .clamp(0.05, 1.0);
                                ev.event.gate = ev.event.gate.scaled(g * 2.0);
                                for tone in ev.event.chord_tones_mut() {
                                    tone.gate = tone.gate.scaled(g * 2.0);
                                }
                            }
                        }
                    }
                    TransformOp::Control { target } => {
                        let curve = *side
                            .first()
                            .context("Control transform requires a value curve side node")?;
                        let start = out.len();
                        self.evaluate_notes_events_memoized(
                            ctx,
                            *main,
                            time,
                            depth + 1,
                            memo,
                            out,
                        )?;
                        for ev in &mut out[start..] {
                            let val = self
                                .value_inner_in(
                                    curve,
                                    time as f64 + f64::from(ev.offset),
                                    ctx.song_step,
                                    ctx.override_scope,
                                    ctx.live_values,
                                )?
                                .clamp(0.0, 1.0);
                            ev.controls.push((target.clone(), val));
                        }
                    }
                    TransformOp::NotesFromValues {
                        degree_offset,
                        velocity,
                        gate,
                    } => {
                        let rhythm = *side
                            .first()
                            .context("Notes from values requires a Rhythm or Notes side node")?;
                        let deg_off = self
                            .effective_node_param(
                                ctx,
                                id,
                                NodeParam::DegreeOffset,
                                f32::from(*degree_offset),
                            )
                            .round() as i16;
                        let velocity = Velocity::clamped(self.effective_node_param(
                            ctx,
                            id,
                            NodeParam::NotesVel,
                            velocity.as_f32(),
                        ));
                        let gate = NoteGate::clamped(self.effective_node_param(
                            ctx,
                            id,
                            NodeParam::NotesGate,
                            gate.as_f32(),
                        ));
                        let mut offsets = Vec::with_capacity(4);
                        self.evaluate_rhythm_offsets_memoized(
                            ctx,
                            rhythm,
                            time,
                            depth + 1,
                            memo,
                            &mut offsets,
                        )?;
                        for offset in offsets {
                            let degree = (self
                                .value_inner_in(
                                    *main,
                                    time as f64 + f64::from(offset),
                                    ctx.song_step,
                                    ctx.override_scope,
                                    ctx.live_values,
                                )?
                                .round() as i32
                                + i32::from(deg_off)
                                + 1)
                            .clamp(i32::from(cadence_music::pitch::MIN_DEGREE), i32::from(cadence_music::pitch::MAX_DEGREE))
                                as i16;
                            let mut event = NoteEvent::degree(0, degree)
                                .with_velocity(velocity)
                                .with_gate(gate);
                            event.set_offset_clamped(offset);
                            shift_degrees(&mut event, ctx.harmony);
                            out.push(EvaluatedEvent {
                                offset,
                                event,
                                controls: Vec::new(),
                            });
                        }
                    }
                    TransformOp::TimeScale { num, den } => {
                        let (rate, src_start, src_end, first_step, last_step) =
                            timescale_window(time, *num, *den);
                        let mut tmp = Vec::with_capacity(4);
                        for st in first_step..=last_step {
                            tmp.clear();
                            self.evaluate_notes_events_memoized(
                                ctx,
                                *main,
                                st,
                                depth + 1,
                                memo,
                                &mut tmp,
                            )?;
                            for mut ev in tmp.drain(..) {
                                let exact_src = st as f64 + f64::from(ev.offset);
                                if crate::evaluator::in_timescale_window(exact_src, src_start, src_end) {
                                    let new_off =
                                        ((exact_src - src_start) / rate).clamp(0.0, 0.9999) as f32;
                                    ev.offset = new_off;
                                    ev.event.set_offset_clamped(new_off);
                                    ev.event.gate =
                                        NoteGate::clamped(ev.event.gate.as_f32() / rate as f32);
                                    for tone in ev.event.chord_tones_mut() {
                                        tone.gate =
                                            NoteGate::clamped(tone.gate.as_f32() / rate as f32);
                                    }
                                    out.push(ev);
                                }
                            }
                        }
                    }
                    TransformOp::Swing { amount } => {
                        let shift = self
                            .effective_node_param(ctx, id, NodeParam::SwingAmount, *amount)
                            .clamp(*SWING_AMOUNT.start(), *SWING_AMOUNT.end());
                        if time.rem_euclid(2) == 1 {
                            if shift <= 0.0 {
                                self.evaluate_notes_events_memoized(
                                    ctx,
                                    *main,
                                    time,
                                    depth + 1,
                                    memo,
                                    out,
                                )?;
                            } else {
                                let mut tmp = Vec::with_capacity(4);
                                self.evaluate_notes_events_memoized(
                                    ctx,
                                    *main,
                                    time,
                                    depth + 1,
                                    memo,
                                    &mut tmp,
                                )?;
                                for mut ev in tmp {
                                    let shifted = f64::from(ev.offset) + f64::from(shift);
                                    if shifted < 1.0 {
                                        let off = (shifted as f32).clamp(0.0, 0.9999);
                                        ev.offset = off;
                                        ev.event.set_offset_clamped(off);
                                        out.push(ev);
                                    }
                                }
                            }
                        } else {
                            if let Some(prev_ctx) = self.prev_step_eval_context(ctx, *main, time) {
                                let prev_shift = self
                                    .effective_node_param(
                                        &prev_ctx,
                                        id,
                                        NodeParam::SwingAmount,
                                        *amount,
                                    )
                                    .clamp(*SWING_AMOUNT.start(), *SWING_AMOUNT.end());
                                if prev_shift > 0.0 {
                                    let mut prev = Vec::with_capacity(4);
                                    self.evaluate_notes_events_memoized(
                                        &prev_ctx,
                                        *main,
                                        time - 1,
                                        depth + 1,
                                        memo,
                                        &mut prev,
                                    )?;
                                    for mut ev in prev {
                                        let shifted = f64::from(ev.offset) + f64::from(prev_shift);
                                        if shifted >= 1.0 {
                                            let off = ((shifted - 1.0) as f32).clamp(0.0, 0.9999);
                                            ev.offset = off;
                                            ev.event.set_offset_clamped(off);
                                            bake_carryover_key_if_changed(
                                                &prev_ctx,
                                                ctx,
                                                &mut ev.event,
                                            );
                                            out.push(ev);
                                        }
                                    }
                                }
                            }
                            self.evaluate_notes_events_memoized(
                                ctx,
                                *main,
                                time,
                                depth + 1,
                                memo,
                                out,
                            )?;
                        }
                    }
                    TransformOp::Ratchet { count } => {
                        let resolve_count = |eval_ctx: &EvalContext<'_>| -> u8 {
                            (self
                                .effective_node_param(
                                    eval_ctx,
                                    id,
                                    NodeParam::RatchetCount,
                                    f32::from(*count),
                                )
                                .round() as i32)
                                .clamp(
                                    i32::from(*RATCHET_COUNT.start()),
                                    i32::from(*RATCHET_COUNT.end()),
                                ) as u8
                        };
                        let emit_ratchet =
                            |ev: EvaluatedEvent,
                             n: u8,
                             carry_from_prev: bool,
                             dest: &mut Vec<EvaluatedEvent>| {
                                let step_span = 1.0 / f32::from(n);
                                for k in 0..n {
                                    let raw = f64::from(ev.offset) + f64::from(k) / f64::from(n);
                                    let off = if carry_from_prev {
                                        if raw < 1.0 {
                                            continue;
                                        }
                                        ((raw - 1.0) as f32).clamp(0.0, 0.9999)
                                    } else {
                                        if raw >= 1.0 {
                                            continue;
                                        }
                                        (raw as f32).clamp(0.0, 0.9999)
                                    };
                                    let mut hit = ev.event.clone();
                                    let scale = (1.0 - 0.05 * f32::from(k)).max(0.5);
                                    hit.set_offset_clamped(off);
                                    hit.velocity = Velocity::clamped(
                                        (hit.velocity.as_f32() * scale).max(0.05),
                                    );
                                    hit.gate = hit.gate.scaled(step_span);
                                    for tone in hit.chord_tones_mut() {
                                        tone.velocity = Velocity::clamped(
                                            (tone.velocity.as_f32() * scale).max(0.05),
                                        );
                                        tone.gate = tone.gate.scaled(step_span);
                                    }
                                    dest.push(EvaluatedEvent {
                                        offset: off,
                                        event: hit,
                                        controls: ev.controls.clone(),
                                    });
                                }
                            };
                        let mut tmp = Vec::with_capacity(4);
                        if let Some(prev_ctx) = self.prev_step_eval_context(ctx, *main, time) {
                            let prev_n = resolve_count(&prev_ctx);
                            if prev_n > 1 {
                                self.evaluate_notes_events_memoized(
                                    &prev_ctx,
                                    *main,
                                    time - 1,
                                    depth + 1,
                                    memo,
                                    &mut tmp,
                                )?;
                                for mut ev in tmp.drain(..) {
                                    bake_carryover_key_if_changed(&prev_ctx, ctx, &mut ev.event);
                                    emit_ratchet(ev, prev_n, true, out);
                                }
                            }
                        }
                        let cur_n = resolve_count(ctx);
                        self.evaluate_notes_events_memoized(
                            ctx,
                            *main,
                            time,
                            depth + 1,
                            memo,
                            &mut tmp,
                        )?;
                        for ev in tmp.drain(..) {
                            emit_ratchet(ev, cur_n, false, out);
                        }
                    }
                    TransformOp::Shift { steps } => {
                        let s = self
                            .effective_node_param(ctx, id, NodeParam::ShiftSteps, *steps as f32)
                            .round() as i32;
                        self.evaluate_notes_events_memoized(
                            ctx,
                            *main,
                            time - i64::from(s),
                            depth + 1,
                            memo,
                            out,
                        )?;
                    }
                    TransformOp::Reverse => {
                        let period = self.cached_node_period(ctx.override_scope, *main, memo)?;
                        let (rev_zero, rev_frac) = reverse_step_pair_i64(time, period);
                        let mut tmp = Vec::with_capacity(4);
                        if rev_zero == rev_frac {
                            self.evaluate_notes_events_memoized(
                                ctx,
                                *main,
                                rev_zero,
                                depth + 1,
                                memo,
                                &mut tmp,
                            )?;
                            for mut ev in tmp.drain(..) {
                                let off = if ev.offset > 1e-6 {
                                    (1.0 - ev.offset).clamp(0.0, 0.9999)
                                } else {
                                    0.0
                                };
                                ev.offset = off;
                                ev.event.set_offset_clamped(off);
                                out.push(ev);
                            }
                        } else {
                            self.evaluate_notes_events_memoized(
                                ctx,
                                *main,
                                rev_zero,
                                depth + 1,
                                memo,
                                &mut tmp,
                            )?;
                            for mut ev in tmp.drain(..) {
                                if ev.offset <= 1e-6 {
                                    ev.offset = 0.0;
                                    ev.event.set_offset_clamped(0.0);
                                    out.push(ev);
                                }
                            }
                            self.evaluate_notes_events_memoized(
                                ctx,
                                *main,
                                rev_frac,
                                depth + 1,
                                memo,
                                &mut tmp,
                            )?;
                            for mut ev in tmp.drain(..) {
                                if ev.offset > 1e-6 {
                                    let off = (1.0 - ev.offset).clamp(0.0, 0.9999);
                                    ev.offset = off;
                                    ev.event.set_offset_clamped(off);
                                    out.push(ev);
                                }
                            }
                        }
                    }
                    TransformOp::Chance { probability, seed } => {
                        let prob = self
                            .effective_node_param(ctx, id, NodeParam::ChanceProb, *probability)
                            .clamp(0.0, 1.0);
                        let mut tmp = Vec::with_capacity(4);
                        self.evaluate_notes_events_memoized(
                            ctx,
                            *main,
                            time,
                            depth + 1,
                            memo,
                            &mut tmp,
                        )?;
                        tmp.sort_by(|a, b| a.offset.total_cmp(&b.offset));
                        for (i, ev) in tmp.into_iter().enumerate() {
                            if crate::evaluate::det_hash(*seed, id, time, i as u32) < prob {
                                out.push(ev);
                            }
                        }
                    }
                    TransformOp::Every { interval } => {
                        let alt = *side
                            .first()
                            .context("Every transform requires an alternative side node")?;
                        let target = self.resolve_every_target_memoized(
                            ctx.override_scope,
                            *interval,
                            *main,
                            alt,
                            time,
                            memo,
                        )?;
                        self.evaluate_notes_events_memoized(
                            ctx,
                            target,
                            time,
                            depth + 1,
                            memo,
                            out,
                        )?;
                    }
                    TransformOp::Arp { .. } => {
                        self.visit_arp_tones(
                            ctx,
                            node,
                            time,
                            depth,
                            memo,
                            |tone, off, sub_span| {
                                let mut event = NoteEvent::note(0, tone.pitch)
                                    .with_velocity(tone.velocity)
                                    .with_gate(NoteGate::clamped(
                                        (0.72 * sub_span).clamp(0.08, 2.0),
                                    ));
                                event.set_offset_clamped(off);
                                out.push(EvaluatedEvent {
                                    offset: off,
                                    event,
                                    controls: tone.controls.clone(),
                                });
                            },
                        )?;
                    }
                    TransformOp::RangeFold {
                        low_midi,
                        high_midi,
                    } => {
                        let raw_lo = self
                            .effective_node_param(
                                ctx,
                                id,
                                NodeParam::RangeLow,
                                f32::from(*low_midi),
                            )
                            .round()
                            .clamp(0.0, 127.0) as i32;
                        let raw_hi = self
                            .effective_node_param(
                                ctx,
                                id,
                                NodeParam::RangeHigh,
                                f32::from(*high_midi),
                            )
                            .round()
                            .clamp(0.0, 127.0) as i32;
                        let (lo, hi) = if raw_lo <= raw_hi {
                            (raw_lo, raw_hi)
                        } else {
                            (raw_hi, raw_lo)
                        };
                        let start = out.len();
                        self.evaluate_notes_events_memoized(
                            ctx,
                            *main,
                            time,
                            depth + 1,
                            memo,
                            out,
                        )?;
                        let fold = |midi: u8| -> u8 {
                            let mut m = i32::from(midi);
                            while m < lo {
                                m += 12;
                            }
                            while m > hi {
                                m -= 12;
                            }
                            m.clamp(lo, hi) as u8
                        };
                        let folded = |pitch: cadence_music::event::Pitch| match pitch {
                            cadence_music::event::Pitch::Degree { .. } => cadence_music::event::Pitch::from_midi_in_key(
                                fold(ctx.midi_of(pitch)),
                                ctx.root_midi,
                                ctx.scale,
                            ),
                            cadence_music::event::Pitch::Midi(_) => pitch,
                        };
                        for ev in &mut out[start..] {
                            ev.event.pitch = folded(ev.event.pitch);
                            for tone in ev.event.chord_tones_mut() {
                                tone.pitch = folded(tone.pitch);
                            }
                        }
                    }
                    TransformOp::Concat => {
                        let (chosen, rem) = self.resolve_concat_step_memoized(
                            ctx.override_scope,
                            *main,
                            side,
                            time,
                            memo,
                        )?;
                        self.evaluate_notes_events_memoized(
                            ctx,
                            chosen,
                            rem,
                            depth + 1,
                            memo,
                            out,
                        )?;
                    }
                    TransformOp::Stack => {
                        for input in std::iter::once(*main).chain(side.iter().copied()) {
                            self.evaluate_notes_events_memoized(
                                ctx,
                                input,
                                time,
                                depth + 1,
                                memo,
                                out,
                            )?;
                        }
                    }
                }
            }
            NodeBody::Rhythm { .. }
            | NodeBody::Euclidean { .. }
            | NodeBody::Values { .. }
            | NodeBody::SeededValues { .. } => {
                bail!("Expected Notes material");
            }
        }
        Ok(())
    }
}
