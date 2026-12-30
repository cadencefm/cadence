//! Live timeline compilation: a sliding ring of steps compiled from the same
//! retained nodes, lanes, and sections as an arrangement.
//!
//! Each live step evaluates either the lane's active override or, when a timeline
//! segment is present, the arrangement underneath. An optional [`Audition`]
//! either plays alone (when transport is parked) or layers cleanly into the live
//! mix on the launch boundary.
use super::{
    ContextMode, EventOrigin, Id, Launchable, LiveFlags, MacroControl, Modulation, PhaseMode,
    Project, VoiceSlots, MAX_BARS,
};
use crate::mixer::{Rack, MAX_VOICE_RACKS};
use crate::params::{AddressClass, ConductorSlotParam, ParamRef};
use crate::rack::RackPatch;
use crate::score::{LiveWindow, ScoreWindow, SongStep};
use crate::timeline::Segment;
use anyhow::{ensure, Result};
use std::borrow::Cow;

pub const LIVE_RING_BARS: usize = 64;
pub const LIVE_RING_STEPS: u64 = 1024;
/// Synthetic Voice Rack id used when auditioning in a project with no Voice Racks.
pub const AUDITION_RACK_ID: Id = u64::MAX - 1;

/// A lane playing a node by value since `anchor` (the transport step it landed on).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Override {
    pub lane: Id,
    pub entry: Launchable,
    pub anchor: u64,
}

/// An in-context node audition on the live ring.
/// Never authored, never recorded in takes, never kept by Keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Audition {
    pub node: Id,
    pub rack: Id,
    pub anchor: u64,
    pub length: usize,
    /// When true (transport was stopped), only the audition plays; when false
    /// (transport is playing), it joins the live mix on `rack` while
    /// leaving every other Voice Rack untouched.
    pub solo: bool,
}

/// What is heard from `from` until the next segment.
#[derive(Clone, Copy, Debug)]
pub struct LiveSegment<'a> {
    pub from: u64,
    pub song: &'a Project,
    pub flags: &'a LiveFlags,
    pub active: &'a [Override],
    /// Arrangement timeline segment playing under lanes with no override, if any.
    pub timeline: Option<Segment>,
    /// Transient node audition active during this segment, if any.
    pub audition: Option<Audition>,
    /// Live values overriding any valid address during this segment.
    pub live_values: &'a [(ParamRef, f32)],
}

impl LiveSegment<'_> {
    /// The song step `transport` plays, counting on past the end of a song that continues.
    fn song_step(&self, transport: u64) -> u64 {
        let song_length = self.song.arrangement_steps() as u64;
        self.timeline
            .and_then(|tl| {
                tl.song_step(transport, song_length)
                    .or_else(|| tl.song_step_unbounded(transport))
            })
            .unwrap_or(transport)
    }
}

impl Override {
    /// Source time for a transport step, or `None` before the override started.
    ///
    /// When a timeline segment is active, `PhaseMode::Song` follows the
    /// timeline's song step (repeating with any loop pass and continuing
    /// monotonically past a continuing end) so kept loop passes match what was
    /// heard.
    pub fn pattern_time(
        &self,
        step: u64,
        timeline: Option<Segment>,
        song_length: u64,
    ) -> Option<i64> {
        if step < self.anchor {
            return None;
        }
        let base = match self.entry.phase {
            PhaseMode::Song | PhaseMode::Section => {
                let song = match timeline {
                    Some(seg) => seg
                        .song_step(step, song_length)
                        .or_else(|| seg.song_step_unbounded(step))?,
                    None => step,
                };
                i64::try_from(song).ok()?
            }
            PhaseMode::Restart => i64::try_from(step.checked_sub(self.anchor)?).ok()?,
        };
        Some(base + i64::from(self.entry.offset_steps))
    }

    /// Source time for a transport step resolved against `project`, honoring
    /// `PhaseMode::Section` relative to the covering section instance's origin (or falling
    /// back to song time outside any section).
    pub fn pattern_time_in(
        &self,
        project: &Project,
        step: u64,
        timeline: Option<Segment>,
    ) -> Option<i64> {
        let song_length = project.arrangement_steps() as u64;
        if self.entry.phase != PhaseMode::Section {
            return self.pattern_time(step, timeline, song_length);
        }
        if step < self.anchor {
            return None;
        }
        let song = match timeline {
            Some(seg) => seg
                .song_step(step, song_length)
                .or_else(|| seg.song_step_unbounded(step))?,
            None => step,
        };
        let origin = project
            .instance_at(song)
            .map_or(0i64, |(inst, _)| i64::from(inst.start_step));
        Some(i64::try_from(song).ok()? - origin + i64::from(self.entry.offset_steps))
    }
}

fn segment_at<'s, 'a>(segments: &'s [LiveSegment<'a>], step: u64) -> &'s LiveSegment<'a> {
    let index = segments.partition_point(|s| s.from <= step);
    &segments[index.saturating_sub(1)]
}

fn ring_step_at(base: u64, ring: u64, at: usize) -> u64 {
    base + (at as u64 + ring - base % ring) % ring
}

fn window_stop_at(segments: &[LiveSegment<'_>], base: u64, end: u64) -> Option<u64> {
    for (index, segment) in segments.iter().enumerate() {
        let seg_start = segment.from.max(base);
        let next_from = segments.get(index + 1).map(|s| s.from);
        let seg_end = next_from.map_or(end, |next| next.min(end));
        if seg_end <= seg_start {
            continue;
        }
        let Some(tl) = segment.timeline else {
            continue;
        };
        let Some(stop) = tl.stop_at(segment.song.arrangement_steps() as u64) else {
            continue;
        };
        let effective_stop = stop.max(seg_start);
        let superseded = next_from.is_some_and(|next| next <= effective_stop);
        if !superseded && effective_stop <= end {
            return Some(effective_stop);
        }
    }
    None
}

struct ArrangementStepCtx<'a, 'b> {
    out: &'b mut super::ScoreBuilder,
    /// What each lane of the segment's song plays.
    sheets: &'a super::Sheets<'a>,
    segment: Segment,
    step: u64,
    at: usize,
    skip_rack: Option<Id>,
    live_values: &'a [(ParamRef, f32)],
}

fn macro_has_sound_binding(mac: &MacroControl) -> bool {
    mac.bindings
        .iter()
        .any(|b| b.target.static_class() != AddressClass::Score)
}

fn macro_has_score_binding(mac: &MacroControl) -> bool {
    mac.bindings
        .iter()
        .any(|b| b.target.static_class() == AddressClass::Score)
}

fn is_tempo_address(addr: ParamRef) -> bool {
    matches!(
        addr,
        ParamRef::Song {
            slot: ConductorSlotParam::Tempo,
        } | ParamRef::Section {
            slot: ConductorSlotParam::Tempo,
            ..
        }
    )
}

fn is_sound_modulation(project: &Project, modulation: &Modulation) -> bool {
    match modulation.target {
        ParamRef::Macro { index } => project
            .macro_control(index)
            .is_some_and(macro_has_sound_binding),
        other => other.static_class() != AddressClass::Score,
    }
}

impl Project {
    /// Compiles the live window `[base, base + LIVE_RING_STEPS)`. `self`
    /// supplies the instruments, patches and mixer that are heard now.
    pub fn compile_live(
        &self,
        flags: &LiveFlags,
        base: u64,
        segments: &[LiveSegment<'_>],
    ) -> Result<ScoreWindow> {
        self.compile_live_window_with_audition(flags, base, LIVE_RING_BARS, segments, None)
    }

    /// Compiles the live window with an optional fallback Rack patch for
    /// auditioning in projects without instruments.
    pub fn compile_live_with_audition(
        &self,
        flags: &LiveFlags,
        base: u64,
        segments: &[LiveSegment<'_>],
        audition_patch: Option<RackPatch>,
    ) -> Result<ScoreWindow> {
        self.compile_live_steps_with_audition(
            flags,
            base,
            LIVE_RING_STEPS,
            segments,
            audition_patch,
        )
    }

    /// The arrangement under a lane with no override, at one transport step.
    fn write_arrangement_step<'a>(
        &'a self,
        lane: &super::Lane,
        ctx: &mut ArrangementStepCtx<'a, '_>,
    ) -> Result<()> {
        let Some(song_step) = ctx
            .segment
            .song_step(ctx.step, self.arrangement_steps() as u64)
        else {
            return Ok(());
        };
        let Some(played) = ctx.sheets.at(lane.id, song_step) else {
            return Ok(());
        };
        let Some(place) = played.as_play() else {
            return Ok(());
        };
        if self.node(place.node).is_none()
            || ctx.skip_rack == Some(lane.rack)
            || ctx.out.rack_index(lane.rack).is_none()
        {
            return Ok(());
        }
        let local = (song_step as i64 - i64::from(place.start_step)) as u32;
        let owner = played.instance;
        let source = |local_step: u32| {
            let at_step = i64::from(place.start_step) + i64::from(local_step);
            super::compile::StepSource {
                time: place.pattern_time(at_step),
                song_step: u64::try_from(at_step).ok(),
                owner,
                exception: place
                    .exceptions
                    .iter()
                    .find(|o| o.step == local_step)
                    .map(|o| o.events.as_slice()),
            }
        };
        let mut sounding = Vec::with_capacity(4);
        self.sounding_events(
            lane,
            place.node,
            place.context,
            Some(place.id),
            &place.voice,
            song_step % 2 == 1,
            source(local),
            (song_step > u64::from(played.from)).then(|| source(local - 1)),
            ctx.live_values,
            &mut sounding,
        )?;
        for event in sounding {
            ctx.out.write_event(
                self,
                super::compile::EventWrite {
                    at: ctx.at,
                    offset: event.offset,
                    ctx: event.ctx,
                    event: event.event,
                    controls: event.controls,
                    origin: EventOrigin {
                        song_step: u32::try_from(ctx.step).unwrap_or(u32::MAX),
                        lane: lane.id,
                        placement: place.id,
                        node: place.node,
                        rack: lane.rack,
                        pattern_time: event.pattern_time,
                        local_exception: event.local_exception,
                    },
                },
            )?;
        }
        Ok(())
    }

    /// Compiles `bars` musical bars starting at `base` into a live ring score.
    pub fn compile_live_window(
        &self,
        flags: &LiveFlags,
        base: u64,
        bars: usize,
        segments: &[LiveSegment<'_>],
    ) -> Result<ScoreWindow> {
        self.compile_live_window_with_audition(flags, base, bars, segments, None)
    }

    /// Compiles `bars` musical bars starting at `base` into a live ring score, synthesizing
    /// a temporary audition instrument if an [`Audition`] targets an absent id.
    pub fn compile_live_window_with_audition(
        &self,
        flags: &LiveFlags,
        base: u64,
        bars: usize,
        segments: &[LiveSegment<'_>],
        audition_patch: Option<RackPatch>,
    ) -> Result<ScoreWindow> {
        self.compile_live_window_with_grooves(
            flags,
            base,
            bars,
            segments,
            audition_patch,
            crate::filter_patterns::FilterGrooveCatalog::empty_compiled(),
        )
    }

    /// Compiles `bars` musical bars starting at `base` into a live ring score with an explicit
    /// compiled filter groove bank.
    pub fn compile_live_window_with_grooves(
        &self,
        flags: &LiveFlags,
        base: u64,
        bars: usize,
        segments: &[LiveSegment<'_>],
        audition_patch: Option<RackPatch>,
        filter_grooves: std::sync::Arc<[crate::filter_patterns::CompiledFilterPattern]>,
    ) -> Result<ScoreWindow> {
        ensure!(
            (1..=MAX_BARS).contains(&bars),
            "Live window must be 1..{MAX_BARS} bars"
        );
        let ring = (bars * self.time_signature.steps_per_bar()) as u64;
        self.compile_live_steps_with_grooves(
            flags,
            base,
            ring,
            segments,
            audition_patch,
            filter_grooves,
        )
    }

    /// Compiles `[base, base + ring_steps)` into a live ring score, synthesizing
    /// a temporary audition instrument if an [`Audition`] targets an absent id.
    pub fn compile_live_steps_with_audition(
        &self,
        flags: &LiveFlags,
        base: u64,
        ring_steps: u64,
        segments: &[LiveSegment<'_>],
        audition_patch: Option<RackPatch>,
    ) -> Result<ScoreWindow> {
        self.compile_live_steps_with_grooves(
            flags,
            base,
            ring_steps,
            segments,
            audition_patch,
            crate::filter_patterns::FilterGrooveCatalog::empty_compiled(),
        )
    }

    /// Compiles `[base, base + ring_steps)` into a live ring score with an explicit
    /// compiled filter groove bank.
    pub fn compile_live_steps_with_grooves(
        &self,
        flags: &LiveFlags,
        base: u64,
        ring_steps: u64,
        segments: &[LiveSegment<'_>],
        audition_patch: Option<RackPatch>,
        filter_grooves: std::sync::Arc<[crate::filter_patterns::CompiledFilterPattern]>,
    ) -> Result<ScoreWindow> {
        self.compile_window(
            flags,
            crate::live::Window::new(base, ring_steps),
            segments,
            audition_patch,
            filter_grooves,
        )
    }

    pub(crate) fn compile_window(
        &self,
        flags: &LiveFlags,
        window: crate::live::Window<'_>,
        segments: &[LiveSegment<'_>],
        audition_patch: Option<RackPatch>,
        filter_grooves: std::sync::Arc<[crate::filter_patterns::CompiledFilterPattern]>,
    ) -> Result<ScoreWindow> {
        let (base, ring, end) = window.bounds()?;
        let spb = self.time_signature.steps_per_bar().max(1) as u64;
        let bars = (ring.div_ceil(spb) as usize).clamp(1, MAX_BARS);
        ensure!(
            segments.first().is_some_and(|s| s.from <= base),
            "Live compile needs a segment covering its first step"
        );
        ensure!(
            segments.windows(2).all(|w| w[0].from <= w[1].from),
            "Live segments must be ordered"
        );
        let solo_audition_any = segments
            .iter()
            .any(|s| s.audition.is_some_and(|aud| aud.solo));
        let missing_audition_rack = segments
            .iter()
            .filter_map(|s| s.audition.map(|aud| aud.rack))
            .find(|&id| self.voice_rack(id).is_none());
        let statics: Cow<'_, Project> = if let Some(aud_id) = missing_audition_rack {
            ensure!(
                self.voice_racks().count() < MAX_VOICE_RACKS,
                "Cannot synthesize audition voice rack: project already has {MAX_VOICE_RACKS} voice racks"
            );
            let mut cloned = self.clone();
            cloned.racks.push(Rack::voice(
                aud_id,
                "Audition Init",
                audition_patch.unwrap_or_else(RackPatch::default_synth),
            ));
            Cow::Owned(cloned)
        } else {
            Cow::Borrowed(self)
        };
        let empty_flags = LiveFlags::default();
        let builder_flags = if solo_audition_any {
            &empty_flags
        } else {
            flags
        };
        let mut all_seg_live: Vec<(ParamRef, f32)> = Vec::new();
        for seg in segments {
            for &(addr, val) in seg.live_values {
                if !all_seg_live.iter().any(|(a, _)| *a == addr) {
                    all_seg_live.push((addr, val));
                }
            }
        }
        let mut out = statics.score_builder_with_live_and_grooves(
            bars,
            ring as usize,
            builder_flags,
            &all_seg_live,
            filter_grooves,
        )?;
        let stop_at = if solo_audition_any {
            None
        } else {
            window_stop_at(segments, base, end)
        };
        out.live_window = Some(LiveWindow {
            start: base,
            end,
            stop_at,
        });
        out.song_steps = vec![SongStep::default(); ring as usize];
        let notes = window.notes_for(&statics, segments);
        let mut eval_buf = Vec::new();
        // What each segment's song plays on each lane, resolved once.
        let sheets: Vec<_> = if notes.is_none() {
            segments
                .iter()
                .map(|segment| segment.song.sheets())
                .collect()
        } else {
            Vec::new()
        };
        let default_voice = VoiceSlots::default();
        for step in base..end {
            let segment_index = segments
                .partition_point(|s| s.from <= step)
                .saturating_sub(1);
            let segment = &segments[segment_index];
            let song = segment.song;
            let seg_flags = segment.flags;
            let at = (step % ring) as usize;
            let active_audition = segment.audition.filter(|aud| step >= aud.anchor);
            let solo_audition = segment.audition.is_some_and(|aud| aud.solo);
            let skip_rack = active_audition.map(|aud| aud.rack);

            let song_step = segment.song_step(step);
            // Soloed material runs on its own steps, whatever length the song is.
            out.song_steps[at] = if solo_audition {
                SongStep { step, ended: None }
            } else {
                SongStep {
                    step: song_step,
                    ended: segment
                        .timeline
                        .and_then(|tl| tl.passage_ended_at(step, song.arrangement_steps() as u64)),
                }
            };
            out.step_bpm[at] = if solo_audition {
                statics.tempo_at(song_step, segment.live_values)
            } else {
                song.tempo_at(song_step, segment.live_values)
            };

            if notes.is_some() {
                continue;
            }
            if !solo_audition {
                // A live Override replaces what its own lane plays. Other lanes keep playing,
                // including lanes that play the same Voice Rack.
                for lane in &song.lanes {
                    if !seg_flags.lane_enabled(lane.id) {
                        continue;
                    }
                    let Some(active) = segment.active.iter().find(|a| a.lane == lane.id) else {
                        continue;
                    };
                    if song.node(active.entry.node).is_none()
                        || skip_rack == Some(lane.rack)
                        || statics.voice_rack(lane.rack).is_none()
                    {
                        continue;
                    }
                    // A launched item reads Conductor context by time (`ContextMode::Follow`)
                    // and Voice context from its own lane (`lane.rack`, `lane.voice`).
                    let source = |at_step: u64| {
                        let time = active.pattern_time_in(song, at_step, segment.timeline)?;
                        Some(super::compile::StepSource {
                            time,
                            song_step: Some(segment.song_step(at_step)),
                            owner: None,
                            exception: None,
                        })
                    };
                    let Some(now) = source(step) else {
                        continue;
                    };
                    let mut sounding = Vec::with_capacity(4);
                    song.sounding_events(
                        lane,
                        active.entry.node,
                        ContextMode::Follow,
                        None,
                        &default_voice,
                        now.song_step.unwrap_or(step) % 2 == 1,
                        now,
                        step.checked_sub(1).and_then(source),
                        segment.live_values,
                        &mut sounding,
                    )?;
                    for event in sounding {
                        out.write_event(
                            song,
                            super::compile::EventWrite {
                                at,
                                offset: event.offset,
                                ctx: event.ctx,
                                event: event.event,
                                controls: event.controls,
                                origin: EventOrigin {
                                    song_step: u32::try_from(step).unwrap_or(u32::MAX),
                                    lane: lane.id,
                                    placement: 0,
                                    node: active.entry.node,
                                    rack: lane.rack,
                                    pattern_time: event.pattern_time,
                                    local_exception: false,
                                },
                            },
                        )?;
                    }
                }
                // Arrangement placements on lanes without an active Override.
                if let Some(tl) = segment.timeline {
                    let mut ctx = ArrangementStepCtx {
                        out: &mut out,
                        sheets: &sheets[segment_index],
                        segment: tl,
                        step,
                        at,
                        skip_rack,
                        live_values: segment.live_values,
                    };
                    for lane in &song.lanes {
                        if !seg_flags.lane_enabled(lane.id)
                            || segment.active.iter().any(|a| a.lane == lane.id)
                        {
                            continue;
                        }
                        song.write_arrangement_step(lane, &mut ctx)?;
                    }
                }
            }

            if let Some(aud) = active_audition {
                let source = if song.node(aud.node).is_some() {
                    song
                } else {
                    statics.as_ref()
                };
                if source.node(aud.node).is_some() && statics.voice_rack(aud.rack).is_some() {
                    let len = aud.length.max(1) as u64;
                    let pattern_time = ((step - aud.anchor) % len) as i64;
                    eval_buf.clear();
                    if crate::evaluate::evaluate_notes_into(
                        source,
                        aud.node,
                        pattern_time,
                        &mut eval_buf,
                    )
                    .is_ok()
                    {
                        for ev in eval_buf.drain(..) {
                            out.write_event(
                                source,
                                super::compile::EventWrite {
                                    at,
                                    offset: ev.offset,
                                    ctx: source.definition_context(),
                                    event: ev.event,
                                    controls: ev.controls,
                                    origin: EventOrigin {
                                        song_step: u32::try_from(step).unwrap_or(u32::MAX),
                                        lane: 0,
                                        placement: 0,
                                        node: aud.node,
                                        rack: aud.rack,
                                        pattern_time,
                                        local_exception: false,
                                    },
                                },
                            )?;
                        }
                    }
                }
            }
        }
        if !solo_audition_any {
            let mut live_addresses: Vec<ParamRef> = Vec::new();
            let mut push_unique = |addr: ParamRef| {
                if !live_addresses.contains(&addr) {
                    live_addresses.push(addr);
                }
            };
            for seg in segments {
                for &(addr, _) in seg.live_values {
                    push_unique(addr);
                }
            }
            out.write_sound_automation(statics.as_ref(), &live_addresses, |at| {
                let step = ring_step_at(base, ring, at);
                let segment = segment_at(segments, step);
                let song = segment.song;
                let song_len = song.arrangement_steps() as u64;
                let mod_step = match segment.timeline {
                    Some(tl) => tl.song_step(step, song_len),
                    None => Some(step),
                };
                (song, mod_step, segment.live_values)
            })?;
        }
        out.finish(notes)
    }

    /// Whether `next` differs from `self` only in per-step timeline/score state (`nodes`,
    /// `lanes`, `sections`, `instances`, `harmony`, `feel`, `bars`, `end`, `timing`,
    /// score-only `macros`, and score `modulations`) that can land on an edit boundary inside
    /// a live ring window.
    ///
    /// Returns `false` when static/immediate sound or global state changed (`instruments`,
    /// `mixer`, `ducks`, `bpm`, `time_signature`, `root_midi`, `scale`, sound-bound `macros`,
    /// or sound `modulations`), so live playback hears those changes immediately and
    /// `Take::compile` swaps the static `ScoreWindow` at that step.
    pub fn timeline_compatible(&self, next: &Project) -> bool {
        let sound_macros_equal = self
            .macros
            .iter()
            .filter(|m| macro_has_sound_binding(m))
            .eq(next.macros.iter().filter(|m| macro_has_sound_binding(m)));
        let sound_mods_self: Vec<(Id, ParamRef, Id, Option<crate::params::ValueMode>)> = self
            .modulations
            .iter()
            .filter(|m| is_sound_modulation(self, m))
            .map(|m| (m.id, m.target, m.node, self.value_mode(m.node).ok()))
            .collect();
        let sound_mods_next: Vec<(Id, ParamRef, Id, Option<crate::params::ValueMode>)> = next
            .modulations
            .iter()
            .filter(|m| is_sound_modulation(next, m))
            .map(|m| (m.id, m.target, m.node, next.value_mode(m.node).ok()))
            .collect();
        let filter_triggers = |proj: &Project| {
            proj.all_effects()
                .filter_map(|dev| match dev.kind {
                    crate::mixer::EffectKind::Filter(patch) => {
                        let compiled = patch
                            .env_node_id
                            .and_then(|nid| proj.compile_filter_node(nid));
                        Some((dev.id, patch.env_node_id, compiled))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        self.racks == next.racks
            && self.master == next.master
            && self.ducks == next.ducks
            && self.bpm == next.bpm
            && self.time_signature == next.time_signature
            && self.root_midi == next.root_midi
            && self.scale == next.scale
            && sound_macros_equal
            && sound_mods_self == sound_mods_next
            && filter_triggers(self) == filter_triggers(next)
    }

    /// True when any section, instance, modulation, or macro drives or overrides tempo
    /// separately from the top-level song `bpm`.
    fn has_dynamic_tempo(&self) -> bool {
        self.sections.iter().any(|s| {
            s.conductor.tempo.is_some() || s.values.iter().any(|(a, _)| is_tempo_address(*a))
        }) || self.instances.iter().any(|i| {
            i.conductor.tempo.is_some() || i.values.iter().any(|(a, _)| is_tempo_address(*a))
        }) || self.modulations.iter().any(|m| is_tempo_address(m.target))
            || self
                .macros
                .iter()
                .any(|m| m.bindings.iter().any(|b| is_tempo_address(b.target)))
    }

    /// Whether `next` can reuse `self`'s compiled events via `patch_score_sound` without
    /// recompiling the score.
    ///
    /// Returns `true` only when sound-only state changed (rack/chain/out parameters,
    /// sound-only macros, or uniform song `bpm` when no section/modulation tempo overrides
    /// exist) and all score-level state (`nodes`, `lanes`, `sections`, `instances`, `bars`,
    /// `time_signature`, `root_midi`, `scale`, `harmony`, `feel`, `end`, `ducks`, `modulations`,
    /// and score-bound `macros`) is unchanged.
    pub fn sound_patch_compatible(&self, next: &Project) -> bool {
        let macros_compatible = self.macros.len() == next.macros.len()
            && self.macros.iter().zip(&next.macros).all(|(a, b)| {
                a.index == b.index
                    && a.bindings == b.bindings
                    && (!macro_has_score_binding(a) || a.value == b.value)
            });
        let voice_structural_equal = |va: Option<&RackPatch>, vb: Option<&RackPatch>| match (va, vb)
        {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.panel_pins == b.panel_pins
                    && a.zones.len() == b.zones.len()
                    && a.zones.iter().zip(&b.zones).all(|(za, zb)| {
                        za.id == zb.id
                            && za.name == zb.name
                            && za.modules.len() == zb.modules.len()
                            && za.modules.iter().zip(&zb.modules).all(|(ma, mb)| {
                                ma.id == mb.id
                                    && ma.name == mb.name
                                    && ma.kind.tag() == mb.kind.tag()
                            })
                            && za.cables.len() == zb.cables.len()
                            && za.cables.iter().zip(&zb.cables).all(|(ca, cb)| {
                                ca.id == cb.id
                                    && ca.from_module == cb.from_module
                                    && ca.from_port == cb.from_port
                                    && ca.to_module == cb.to_module
                                    && ca.to_port == cb.to_port
                            })
                    })
            }
            _ => false,
        };
        let racks_structural_equal = self.racks.len() == next.racks.len()
            && self.racks.iter().zip(&next.racks).all(|(a, b)| {
                a.id == b.id
                    && a.role() == b.role()
                    && voice_structural_equal(a.voice_patch(), b.voice_patch())
                    && a.chain
                        .iter()
                        .map(|d| d.id)
                        .eq(b.chain.iter().map(|d| d.id))
            })
            && self
                .master
                .chain
                .iter()
                .map(|d| d.id)
                .eq(next.master.chain.iter().map(|d| d.id));
        let bpm_compatible = (self.bpm.as_f64() - next.bpm.as_f64()).abs() <= f64::EPSILON
            || (!self.has_dynamic_tempo() && !next.has_dynamic_tempo());

        self.title == next.title
            && self.nodes == next.nodes
            && self.lanes == next.lanes
            && self.sections == next.sections
            && self.instances == next.instances
            && self.bars == next.bars
            && self.time_signature == next.time_signature
            && self.root_midi == next.root_midi
            && self.scale == next.scale
            && self.harmony == next.harmony
            && self.feel == next.feel
            && self.end == next.end
            && self.ducks == next.ducks
            && self.modulations == next.modulations
            && macros_compatible
            && racks_structural_equal
            && bpm_compatible
    }

    /// Whether a lane override's lane and node still exist in this song.
    pub fn override_valid(&self, state: &Override) -> bool {
        self.lane(state.lane).is_some() && self.node(state.entry.node).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macros::{MacroBinding, MacroControl};
    use crate::material::{Key, Node, NodeBody, TransformOp};
    use crate::params::{ConductorSlotParam, NodeParam, RackParam, VoiceSlotParam};

    #[test]
    fn timeline_compatible_and_sound_patch_compatible_classify_sound_vs_score_edits() {
        let base = Project::demo();

        // 1. Node/lane/section/harmony/feel edits: timeline-compatible (land on boundary),
        //    NOT sound-patch-compatible (must recompile score).
        let mut node_edit = base.clone();
        node_edit.nodes[0].name = Some("Renamed Motif".into());
        assert!(base.timeline_compatible(&node_edit));
        assert!(!base.sound_patch_compatible(&node_edit));

        let mut feel_edit = base.clone();
        feel_edit.feel = Some(0.18);
        assert!(base.timeline_compatible(&feel_edit));
        assert!(!base.sound_patch_compatible(&feel_edit));

        // 2. Rack/chain/uniform-BPM edits: immediate (not timeline-compatible),
        //    AND fast-path sound-patch-compatible!
        let mut rack_edit = base.clone();
        rack_edit.racks[0].voice_patch_mut().unwrap().gain_db = -3.0;
        assert!(!base.timeline_compatible(&rack_edit));
        assert!(base.sound_patch_compatible(&rack_edit));

        let mut bpm_edit = base.clone();
        bpm_edit.bpm = crate::domain::Bpm::new(140.0).unwrap();
        assert!(!base.timeline_compatible(&bpm_edit));
        assert!(base.sound_patch_compatible(&bpm_edit));

        // 3. BPM edit when a section sets its own tempo is NOT sound-patch-compatible!
        let mut with_sec_tempo = base.clone();
        with_sec_tempo.sections[1].conductor.tempo = Some(144.0);
        let mut with_sec_tempo_bpm = with_sec_tempo.clone();
        with_sec_tempo_bpm.bpm = crate::domain::Bpm::new(130.0).unwrap();
        assert!(!with_sec_tempo.sound_patch_compatible(&with_sec_tempo_bpm));

        // 4. Sound-bound macro vs Score-bound macro!
        let mut with_sound_macro = base.clone();
        let mut m0 = MacroControl::new(0, "Tone");
        m0.bindings.push(MacroBinding::new(
            ParamRef::Rack {
                rack: 1,
                param: RackParam::Cutoff,
            },
            0.2,
            0.9,
        ));
        with_sound_macro.macros.push(m0);
        let mut moved_sound_macro = with_sound_macro.clone();
        moved_sound_macro.macros[0].value = 0.7;
        assert!(!with_sound_macro.timeline_compatible(&moved_sound_macro));
        assert!(with_sound_macro.sound_patch_compatible(&moved_sound_macro));

        let mut with_score_macro = base.clone();
        let swing_id = with_score_macro.max_id() + 1;
        with_score_macro.nodes.push(Node::named(
            swing_id,
            "Swung",
            NodeBody::Apply {
                op: TransformOp::Swing { amount: 0.1 },
                bypassed: false,
                main: 1,
                side: Vec::new(),
            },
        ));
        let mut m1 = MacroControl::new(1, "Groove");
        m1.bindings.push(MacroBinding::new(
            ParamRef::Node {
                node: swing_id,
                param: NodeParam::SwingAmount,
            },
            0.0,
            1.0,
        ));
        with_score_macro.macros.push(m1);
        let mut moved_score_macro = with_score_macro.clone();
        moved_score_macro.macros[0].value = 0.5;
        assert!(with_score_macro.timeline_compatible(&moved_score_macro));
        assert!(!with_score_macro.sound_patch_compatible(&moved_score_macro));

        // 5. Score modulation vs Sound modulation!
        let mut with_score_mod = base.clone();
        with_score_mod.modulations.push(Modulation {
            id: with_score_mod.max_id() + 1,
            name: "Dyn Mod".into(),
            target: ParamRef::Lane {
                lane: 1,
                slot: VoiceSlotParam::Dynamics,
            },
            node: 7,
        });
        assert!(base.timeline_compatible(&with_score_mod));
        assert!(!base.sound_patch_compatible(&with_score_mod));

        // 6. Song time_signature change invalidates both live timeline reuse and sound patching.
        let mut meter_edit = base.clone();
        meter_edit.time_signature = crate::music::TimeSignature::new(5, 4).unwrap();
        assert!(!base.timeline_compatible(&meter_edit));
        assert!(!base.sound_patch_compatible(&meter_edit));
    }

    #[test]
    fn a_live_window_knows_which_song_step_each_of_its_steps_plays() {
        use crate::music::EndRule;
        let mut project = Project::empty();
        project.bars = crate::domain::BarCount::new(1).unwrap();
        let flags = LiveFlags::default();
        let steps = |segments: &[Segment], solo: bool, at: std::ops::Range<u64>| {
            let segments: Vec<_> = segments
                .iter()
                .map(|&segment| LiveSegment {
                    from: segment.from,
                    song: &project,
                    flags: &flags,
                    active: &[],
                    timeline: Some(segment),
                    audition: solo.then_some(Audition {
                        node: 1,
                        rack: 1,
                        anchor: 0,
                        length: 64,
                        solo,
                    }),
                    live_values: &[],
                })
                .collect();
            let window = project
                .compile_live_window(&flags, 8, 2, &segments)
                .unwrap();
            at.map(|step| window.song_step(step).map(|at| (at.step, at.ended)))
                .collect::<Vec<_>>()
        };
        let whole = |end| Segment::new(0, 0, None, end);
        let on = |step| Some((step, None));
        assert_eq!(
            steps(&[whole(EndRule::Loop)], false, 14..18),
            [on(14), on(15), Some((0, Some(16))), on(1)]
        );
        assert_eq!(
            steps(&[whole(EndRule::Continue)], false, 14..18),
            [on(14), on(15), on(16), on(17)]
        );
        // The way in to a section loop isn't part of its pass.
        let section = Segment::new(0, 0, Some((4, 8)), EndRule::Loop);
        assert_eq!(
            steps(&[section], false, 10..14),
            [on(10), on(11), Some((4, Some(8))), on(5)]
        );
        // A cue to where the song would have looped anyway is still a cue.
        let cue = Segment::new(16, 0, None, EndRule::Loop);
        assert_eq!(
            steps(&[whole(EndRule::Loop), cue], false, 14..18),
            [on(14), on(15), on(0), on(1)]
        );
        let jump = Segment {
            leaves: Some(8),
            ..cue
        };
        assert_eq!(
            steps(&[whole(EndRule::Loop), jump], false, 14..18),
            [on(14), on(15), Some((0, Some(8))), on(1)]
        );
        // Soloed material keeps going where the song would have looped.
        assert_eq!(
            steps(&[whole(EndRule::Loop)], true, 14..18),
            [on(14), on(15), on(16), on(17)]
        );
        // Steps before and after the window haven't been worked out.
        assert_eq!(steps(&[whole(EndRule::Loop)], false, 7..8), [None]);
        assert_eq!(steps(&[whole(EndRule::Loop)], false, 40..41), [None]);
    }

    #[test]
    fn compile_live_window_applies_conductor_by_time_lane_voice_and_step_bpm() {
        let mut project = Project::demo();
        // Section 1 (steps 0..64): song defaults (136 BPM, D minor root 62).
        // Section 2 (steps 64..256): F major (root 65), 148 BPM.
        project.sections[1].conductor.key = Some(Key {
            root_midi: 65,
            scale: vec![0, 2, 4, 5, 7, 9, 11],
        });
        project.sections[1].conductor.tempo = Some(148.0);
        // Lane 1 has Voice transpose +12 and dynamics 50%.
        project.lanes[0].voice.transpose = Some(12);
        project.lanes[0].voice.dynamics = Some(0.5);

        let flags = LiveFlags::default();
        let active = [Override {
            lane: 1,
            entry: Launchable::new(1), // Motif: step 0 = degree 1 (vel 0.78)
            anchor: 0,
        }];
        let seg = Segment::new(0, 0, None, project.end);
        let segments = [LiveSegment {
            from: 0,
            song: &project,
            flags: &flags,
            active: &active,
            timeline: Some(seg),
            audition: None,
            live_values: &[],
        }];
        let win = project
            .compile_live_window(&flags, 0, 8, &segments)
            .unwrap();
        assert!((win.bpm_at(0) - 136.0).abs() < 1e-6);
        assert!((win.bpm_at(64) - 148.0).abs() < 1e-6);

        // At step 0 (Section 1, root 62) + lane transpose +12 => MIDI 74, vel = 0.78 * 0.5 = 0.39.
        let ev0 = win.event_for(0, 0).expect("launched hit at step 0");
        assert_eq!(ev0.midi, 74);
        assert!((ev0.velocity - 0.39).abs() < 1e-4);

        // At step 65 (Section 2, root 65; Motif period 5 => step 65 % 5 == 0 => degree 1)
        // + lane transpose +12 => MIDI 77 (Conductor key by time + Lane voice!).
        let ev65 = win.event_for(0, 65).expect("launched hit at step 65");
        assert_eq!(ev65.midi, 77);
        assert!((ev65.velocity - 0.39).abs() < 1e-4);

        // Live value on Song Tempo overrides step_bpm for inheriting sections (Section 1),
        // while Section 2's explicit written tempo (148 BPM) beats Song overrides until
        // Section 2's own address receives a live override.
        let song_tempo_addr = ParamRef::Song {
            slot: ConductorSlotParam::Tempo,
        };
        let sec2_tempo_addr = ParamRef::Section {
            section: project.sections[1].id,
            slot: ConductorSlotParam::Tempo,
        };
        let norm_120 = ConductorSlotParam::Tempo.normalize(120.0);
        let live_vals = [(song_tempo_addr, norm_120)];
        let segments_live = [LiveSegment {
            live_values: &live_vals,
            ..segments[0]
        }];
        let win_live = project
            .compile_live_window(&flags, 0, 8, &segments_live)
            .unwrap();
        assert!((win_live.bpm_at(0) - 120.0).abs() < 0.05);
        assert!((win_live.bpm_at(64) - 148.0).abs() < 0.05);

        let norm_155 = ConductorSlotParam::Tempo.normalize(155.0);
        let live_vals_both = [(song_tempo_addr, norm_120), (sec2_tempo_addr, norm_155)];
        let segments_live_both = [LiveSegment {
            live_values: &live_vals_both,
            ..segments[0]
        }];
        let win_live_both = project
            .compile_live_window(&flags, 0, 8, &segments_live_both)
            .unwrap();
        assert!((win_live_both.bpm_at(0) - 120.0).abs() < 0.05);
        assert!((win_live_both.bpm_at(64) - 155.0).abs() < 0.05);
    }
}
