//! Authored sampler edits and media publication.
use super::*;
use crate::document::CoalesceKey;
use crate::sample_deck::{active_slice_at_cursor, SampleEdit};
use crate::sample_deck::{compute_fade_frames_for_cursor, format_sample_time, MIN_REGION_FRAMES};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::dsp::{detect_grid_slices, detect_transient_slices};
use cadence_core::dsp::{
    fade_sample_buffers, normalize_sample_buffers, reverse_sample_buffers, slice_regions,
    trim_sample_buffers, MAX_NORMALIZE_TARGET_DBFS, MIN_NORMALIZE_TARGET_DBFS,
};
use cadence_core::rack::{ModuleParam, ModuleSampleKey, SampleLoopMode, SamplerModule, MAX_ZONES};
use cadence_core::sampler::MAX_SAMPLE_SLICES;
use cadence_core::sampler::{encode_wav_with_metadata_bytes, normalize_slices, SampleSlice};

use crate::document::SongEdit;
use crate::workspace::EditFocus;
use cadence_core::rack::module_sample_key;

#[derive(Default)]
pub(crate) struct RegionChange {
    pub sample_start: Option<usize>,
    pub sample_end: Option<usize>,
    pub loop_mode: Option<SampleLoopMode>,
    pub loop_start: Option<usize>,
    pub loop_end: Option<usize>,
    pub loop_xfade_ms: Option<f32>,
}

pub(crate) enum SliceGesture {
    Pointer,
    Nudge { repeat: bool },
}

impl DurableDocument<'_> {
    pub(super) fn plan_sample(
        &self,
        workspace: &workspace::Workspace,
        drag: PointerDragSession,
        edit: SampleEdit,
    ) -> Result<EditDecision> {
        let ui = workspace.sample();
        use crate::sample_deck::SliceEdit;
        let (key, slicing) = match edit {
            SampleEdit::Region { target, change } => {
                let key = drag.key(CoalesceKey::SampleRegion {
                    rack: target.rack_id,
                    zone: target.zone_id,
                    module: target.module_id,
                });
                return self
                    .edit_sample_region(target, change, Some((key, drag.is_active())))
                    .map(EditDecision::Write);
            }
            SampleEdit::Marker {
                target,
                index,
                frame,
                gesture,
            } => {
                return Ok(self
                    .move_slice(target, index, frame, gesture, drag, workspace)?
                    .map_or(EditDecision::Unchanged, EditDecision::Write));
            }
            SampleEdit::Slices(key, slicing) => (key, slicing),
        };
        let sampler = crate::param_ops::sampler_module(self.project(), key)
            .context("Sampler module missing")?;
        let sample = self
            .samples()
            .sample(key)
            .context("Load a sample in the Sample Browser first")?;
        let frames = sample.frames;
        let (start, end) = sampler.crop_bounds(frames);
        let mut landing = None;
        let slices = match slicing {
            SliceEdit::Clear => Vec::new(),
            SliceEdit::Split => {
                const INTRO_FRAMES: usize = 64;
                const MARKER_RADIUS: usize = 8;
                ensure!(
                    end.saturating_sub(start) > MIN_REGION_FRAMES,
                    "Sample is too short to slice"
                );
                let frame = workspace.maybe_snap_frame(sample, ui.cursor_frame(), start, end - 1);
                let mut markers = sampler.slices.clone();
                if markers.is_empty() && frame > start.saturating_add(INTRO_FRAMES) {
                    markers.push(SampleSlice::new(start, None));
                }
                if markers
                    .iter()
                    .any(|m| m.frame.abs_diff(frame) <= MARKER_RADIUS)
                {
                    return Ok(EditDecision::Notice(
                        "A slice marker already sits at the cursor".into(),
                    ));
                }
                ensure!(
                    markers.len() < MAX_SAMPLE_SLICES,
                    "Maximum of {MAX_SAMPLE_SLICES} slice markers reached"
                );
                markers.push(SampleSlice::new(frame, None));
                landing = Some(frame);
                markers
            }
            SliceEdit::Remove => {
                let Some((_, current)) =
                    active_slice_at_cursor(sampler.visible_markers(frames), ui.cursor_frame())
                else {
                    return Ok(EditDecision::Notice(
                        "No slice markers in the crop to delete".into(),
                    ));
                };
                let mut markers = sampler.slices.clone();
                markers.remove(current.index);
                markers
            }
            SliceEdit::Grid => detect_grid_slices(
                start,
                end,
                ui.grid_divisions(),
                &sample.left,
                sample.right.as_deref(),
                sample.sample_rate,
                ui.snap_zero(),
            )
            .into_iter()
            .map(|frame| SampleSlice::new(frame, None))
            .collect(),
            SliceEdit::Detect => detect_transient_slices(
                &sample.left,
                sample.right.as_deref(),
                sample.sample_rate,
                start,
                end,
                ui.sensitivity(),
                ui.min_gap_ms(),
                MAX_SAMPLE_SLICES,
            )
            .into_iter()
            .map(|frame| SampleSlice::new(frame, None))
            .collect(),
        };
        let plan =
            self.apply_set_sampler_slices(key.rack_id, key.zone_id, key.module_id, slices)?;
        Ok(EditDecision::Write(match landing {
            Some(frame) => plan.focus(EditFocus::Slice {
                target: key,
                frame,
                frames,
            }),
            None => plan,
        }))
    }

    fn move_slice(
        &self,
        target: cadence_core::rack::ModuleSampleKey,
        index: usize,
        frame: usize,
        gesture: SliceGesture,
        drag: PointerDragSession,
        workspace: &workspace::Workspace,
    ) -> Result<Option<SongEdit>> {
        let cadence_core::rack::ModuleSampleKey {
            rack_id: inst,
            zone_id: zone,
            module_id: module,
        } = target;
        let key = CoalesceKey::SampleSliceMove {
            rack: inst,
            zone,
            module,
            index,
        };
        let (snap_zero, skip_noop, coalesce) = match gesture {
            SliceGesture::Pointer => (!drag.is_active(), false, (drag.key(key), true)),
            SliceGesture::Nudge { repeat } => (
                workspace.sample().snap_zero() && !repeat,
                true,
                (key, repeat),
            ),
        };
        let smp = crate::param_ops::sampler_module(self.project(), target)
            .context("Sampler module missing")?;
        let Some(marker) = smp.slices.get(index) else {
            return Ok(None);
        };
        let sample = self.samples().sample(target);
        let frames = sample.as_ref().map_or(0, |s| s.frames);
        let sr = sample.as_ref().map_or(0, |s| s.sample_rate);
        let (start, end) = if frames > 0 {
            smp.crop_bounds(frames)
        } else {
            (smp.sample_start, usize::MAX)
        };
        if !(start..end).contains(&marker.frame) {
            return Ok(None);
        }
        let min_f = index.checked_sub(1).map_or(start, |i| {
            smp.slices[i]
                .frame
                .saturating_add(MIN_REGION_FRAMES)
                .max(start)
        });
        let max_f = smp
            .slices
            .get(index + 1)
            .map_or(end, |next| next.frame.min(end))
            .saturating_sub(MIN_REGION_FRAMES);
        if min_f > max_f {
            return Ok(None);
        }
        let raw_next = frame.clamp(min_f, max_f);
        let next_frame = if snap_zero {
            sample.as_ref().map_or(raw_next, |buf| {
                workspace.maybe_snap_frame(buf, raw_next, min_f, max_f)
            })
        } else {
            raw_next
        };
        if skip_noop && next_frame == marker.frame {
            return Ok(None);
        }
        let out = self.plan_sampler_edit(
            inst,
            zone,
            module,
            |s| {
                s.slices[index].frame = next_frame;
                normalize_slices(&mut s.slices, (frames > 0).then_some(frames));
            },
            format!(
                "Moved slice {} → {} (f{next_frame})",
                index + 1,
                format_sample_time(next_frame, sr)
            ),
            Some(coalesce),
        )?;
        Ok(Some(out.focus(EditFocus::Slice {
            target,
            frame: next_frame,
            frames,
        })))
    }

    fn plan_sampler_edit(
        &self,
        rack: Id,
        zone: u16,
        module: u16,
        mutate: impl FnOnce(&mut SamplerModule),
        label: String,
        coalesce: Option<(CoalesceKey, bool)>,
    ) -> Result<SongEdit> {
        let edit = self.sampler_edit(rack, zone, module, mutate)?;
        let plan = SongEdit::new(vec![edit], label);
        Ok(match coalesce {
            Some((key, merge)) => plan.gesture(key, merge),
            None => plan,
        })
    }

    fn sampler_edit(
        &self,
        rack_id: Id,
        zone: u16,
        module: u16,
        mutate: impl FnOnce(&mut SamplerModule),
    ) -> Result<Edit> {
        let mut voice = self
            .project()
            .voice_patch(rack_id)
            .context("Sound Rack missing")?
            .clone();
        let z = voice.zone_mut(zone).context("Rack zone missing")?;
        let m = z.module_mut(module).context("Rack module missing")?;
        match &mut m.kind {
            ModuleKind::Sampler(smp) => mutate(smp),
            _ => bail!("Module {} is not a Sampler", m.name),
        }
        Ok(Edit::UpdateRackVoice { id: rack_id, voice })
    }

    pub(super) fn edit_sample_region(
        &self,
        target: cadence_core::rack::ModuleSampleKey,
        change: RegionChange,
        coalesce: Option<(CoalesceKey, bool)>,
    ) -> Result<SongEdit> {
        let cadence_core::rack::ModuleSampleKey {
            rack_id: instrument,
            zone_id: zone,
            module_id: module,
        } = target;
        let RegionChange {
            sample_start,
            sample_end,
            loop_mode,
            loop_start,
            loop_end,
            loop_xfade_ms,
        } = change;
        if let Some(ms) = loop_xfade_ms {
            ModuleParam::LoopXfade.validate_native(ms)?;
        }
        let (frames, sr) = self
            .samples()
            .sample(module_sample_key(instrument, zone, module))
            .map_or((0, 0), |s| (s.frames, s.sample_rate));
        let mut summary = Vec::new();
        if let Some(s) = sample_start {
            summary.push(format!("start {}", format_sample_time(s, sr)));
        }
        if let Some(e) = sample_end {
            summary.push(if e == 0 {
                "end full".into()
            } else {
                format!("end {}", format_sample_time(e, sr))
            });
        }
        if let Some(lm) = loop_mode {
            summary.push(format!("loop {}", lm.label()));
        }
        if let Some(ls) = loop_start {
            summary.push(format!("loop start {}", format_sample_time(ls, sr)));
        }
        if let Some(le) = loop_end {
            summary.push(format!("loop end {}", format_sample_time(le, sr)));
        }
        if let Some(xf) = loop_xfade_ms {
            summary.push(format!("xfade {xf:.1}ms"));
        }
        let label = if summary.is_empty() {
            "Updated Sampler region".into()
        } else {
            format!("Sampler region: {}", summary.join(" · "))
        };
        self.plan_sampler_edit(
            instrument,
            zone,
            module,
            |smp| {
                if let Some(s) = sample_start {
                    smp.sample_start = if frames > 0 {
                        s.min(frames.saturating_sub(1))
                    } else {
                        s
                    };
                }
                if let Some(e) = sample_end {
                    smp.sample_end = if frames > 0 && e > 0 {
                        e.clamp(smp.sample_start.saturating_add(1).min(frames), frames)
                    } else {
                        e
                    };
                }
                if smp.sample_end > 0 && smp.sample_start >= smp.sample_end {
                    smp.sample_start = smp.sample_end.saturating_sub(1);
                }
                if let Some(ls) = loop_start {
                    smp.loop_start = if frames > 0 {
                        ls.min(frames.saturating_sub(1))
                    } else {
                        ls
                    };
                }
                if let Some(le) = loop_end {
                    smp.loop_end = if frames > 0 && le > 0 {
                        le.clamp(smp.loop_start.saturating_add(1).min(frames), frames)
                    } else {
                        le
                    };
                }
                if smp.loop_end > 0 && smp.loop_start >= smp.loop_end {
                    smp.loop_start = smp.loop_end.saturating_sub(1);
                }
                if let Some(lm) = loop_mode {
                    let mut params = smp.params();
                    params.set_loop_mode(lm, frames);
                    smp.apply_params(params);
                }
                if let Some(xf) = loop_xfade_ms {
                    smp.loop_xfade_ms = xf;
                }
            },
            label,
            coalesce,
        )
    }

    /// Execute `SampleSongOp::SetSamplerSlices`.
    pub(super) fn apply_set_sampler_slices(
        &self,
        instrument: Id,
        zone: u16,
        module: u16,
        slices: Vec<SampleSlice>,
    ) -> Result<SongEdit> {
        let frames = self
            .samples()
            .sample(module_sample_key(instrument, zone, module))
            .map(|s| s.frames);
        let mut normalized = slices;
        normalize_slices(&mut normalized, frames);
        let count = normalized.len();
        let label = if count == 0 {
            "Cleared sample slices".into()
        } else {
            format!(
                "Updated sample slices ({count} marker{})",
                if count == 1 { "" } else { "s" }
            )
        };
        self.plan_sampler_edit(
            instrument,
            zone,
            module,
            |smp| smp.slices = normalized,
            label,
            None,
        )
    }

    pub(super) fn slice_to_kit(
        &self,
        key: ModuleSampleKey,
        at_step: u32,
        replace_existing: bool,
        create_node: bool,
        choke_group: Option<u8>,
        kit_name: Option<String>,
    ) -> Result<SongEdit> {
        let rack_id = key.rack_id;
        let source_rack = self
            .project()
            .voice_rack(rack_id)
            .context("Source Sound Rack missing")?
            .clone();
        let source_smp = crate::param_ops::sampler_module(self.project(), key)
            .context("Source Sampler module missing")?
            .clone();
        let sample = self
            .samples()
            .sample(key)
            .context("Load a sample before slicing to a Rack kit")?;
        let frames = sample.frames;
        let (crop_start, crop_end) = source_smp.crop_bounds(frames);
        let regions = source_smp.kit_markers(frames)?;
        let pad_count = regions.clone().count();

        let base_label = kit_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                if !sample.name.trim().is_empty() {
                    sample.name.clone()
                } else {
                    source_rack.name.clone()
                }
            });
        let kit_patch = RackPatch::from_sample_slices(
            &base_label,
            &source_smp,
            frames,
            choke_group.or(Some(1)),
        )?;

        let keys: Vec<_> = kit_patch.zones.iter().map(|z| z.low_midi).collect();
        let first_zone = kit_patch
            .zones
            .first()
            .context("No zones in sliced kit")?
            .id;
        ensure!(
            keys.len() == pad_count,
            "Each playable slice needs a destination zone"
        );
        let mut edits = Vec::new();
        let project = self.project();
        let mut id_count = 0usize;
        if !replace_existing {
            id_count += 1; // unified Voice Rack
        }
        if create_node {
            id_count += 3; // node + lane + placement
        }
        let ids = self.document().fresh_ids(id_count)?;
        let mut id_cursor = 0usize;

        let (target_rack_id, rack_display_name) = if replace_existing {
            edits.push(Edit::ReplaceRackVoice {
                id: rack_id,
                voice: kit_patch,
            });
            (rack_id, source_rack.name.clone())
        } else {
            let new_rack_id = ids[id_cursor];
            id_cursor += 1;
            let raw_name = if base_label.to_ascii_lowercase().ends_with("kit") {
                base_label.clone()
            } else {
                format!("{base_label} Kit")
            };
            let rack_name = crate::unique_name(
                &raw_name,
                project.racks.iter().map(|r| r.name.as_str()),
                None,
            );
            edits.push(Edit::CreateRack {
                rack: Rack::voice(new_rack_id, rack_name.clone(), kit_patch),
            });
            (new_rack_id, rack_name)
        };

        let mut created_node: Option<(Id, Id, Id, usize)> = None;
        if create_node {
            let node_id = ids[id_cursor];
            let lane_id = ids[id_cursor + 1];
            let placement_id = ids[id_cursor + 2];

            let crop_span = crop_end.saturating_sub(crop_start).max(1);
            let step_secs = project.bpm.step_seconds();
            let crop_secs = crop_span as f64 / f64::from(sample.sample_rate.max(1));
            let raw_steps = (crop_secs / step_secs).round() as usize;
            let spb = project
                .time_signature_at(u64::from(at_step))
                .steps_per_bar()
                .max(1);
            let half_bar = (spb / 2).max(1);
            let musical_len = if raw_steps <= half_bar {
                half_bar
            } else if raw_steps <= spb {
                spb
            } else if raw_steps <= spb * 2 {
                spb * 2
            } else {
                raw_steps.div_ceil(spb) * spb
            };
            let pat_len = musical_len
                .max(pad_count)
                .clamp(1, cadence_core::material::MAX_LITERAL_STEPS);
            // Reserve one slot for each remaining slice so collisions near
            // the end cannot send a later trigger back to the first beat.
            let mut placed_steps = Vec::with_capacity(pad_count);
            let mut next = 0;
            for (i, marker) in regions.enumerate() {
                let fraction =
                    marker.start_frame.saturating_sub(crop_start) as f64 / crop_span as f64;
                let ideal = (fraction * pat_len as f64).round() as usize;
                let step = ideal.clamp(next, pat_len - (pad_count - i));
                placed_steps.push((step, i));
                next = step + 1;
            }
            let mut events = Vec::with_capacity(placed_steps.len());
            for idx_pos in 0..placed_steps.len() {
                let (step_idx, slice_i) = placed_steps[idx_pos];
                let next_step = placed_steps
                    .get(idx_pos + 1)
                    .map(|&(s, _)| s)
                    .unwrap_or(pat_len);
                let gate = (next_step.saturating_sub(step_idx).max(1) as f32).clamp(0.5, 16.0);
                // A slice is triggered by its own key whatever the song key becomes.
                let midi = keys[slice_i];
                let mut ev = cadence_core::music::NoteEvent::midi(step_idx as u32, midi);
                ev.velocity = Velocity::new(0.9)?;
                ev.gate = NoteGate::new(gate)?;
                events.push(ev);
            }

            let node_name = crate::unique_name(
                &format!("{rack_display_name} Slices"),
                project.nodes.iter().filter_map(|n| n.name_str()),
                None,
            );
            let lane_name = crate::unique_name(
                &rack_display_name,
                project.lanes.iter().map(|l| l.name.as_str()),
                None,
            );
            let bar_map = project.bar_map();
            let start_step = bar_map.snap_bar_down(u64::from(at_step)) as u32;
            let bar_spb = bar_map.bar_at_step(u64::from(start_step)).length_steps;
            let length_steps = (pat_len as u32).max(bar_spb).div_ceil(bar_spb) * bar_spb;
            let needed_bars = bar_map.bars_covering(u64::from(start_step + length_steps));
            ensure!(
                needed_bars <= cadence_core::material::MAX_BARS,
                "Slice pattern exceeds the arrangement limit"
            );
            if needed_bars > project.bars.get() {
                edits.push(Edit::SetBars { bars: needed_bars });
            }

            edits.push(Edit::PutNode {
                node: cadence_core::material::Node::named(
                    node_id,
                    node_name,
                    cadence_core::material::NodeBody::Notes {
                        length_steps: pat_len as u32,
                        events,
                    },
                ),
            });
            edits.push(Edit::PutLane {
                lane: Lane {
                    id: lane_id,
                    name: lane_name,
                    rack: target_rack_id,
                    voice: cadence_core::material::VoiceSlots::default(),
                    launch: vec![cadence_core::material::Launchable {
                        node: node_id,
                        phase: PhaseMode::Restart,
                        offset_steps: 0,
                    }],
                    placements: vec![Placement {
                        id: placement_id,
                        node: node_id,
                        start_step: start_step as i32,
                        length_steps,
                        phase: PhaseMode::Restart,
                        offset_steps: 0,
                        context: cadence_core::material::ContextMode::Follow,
                        voice: cadence_core::material::VoiceSlots::default(),
                        exceptions: Vec::new(),
                    }],
                },
            });
            created_node = Some((node_id, lane_id, placement_id, pat_len));
        }

        let marker_count = source_smp.visible_markers(frames).count();
        let truncation = if marker_count > MAX_ZONES {
            format!(" (capped from {marker_count} to {MAX_ZONES} zones)")
        } else {
            String::new()
        };
        let label = match created_node {
            Some((_, _, _, pat_len)) => format!(
                "Sliced {pad_count} regions → '{rack_display_name}' ({pad_count} zones + {pat_len}-step node){truncation}"
            ),
            None => format!("Sliced {pad_count} regions → '{rack_display_name}' ({pad_count} zones){truncation}"),
        };

        Ok(SongEdit::new(edits, label).focus(EditFocus::Kit {
            rack: target_rack_id,
            zone: first_zone,
            trigger: created_node.map(|(node, lane, placement, _)| workspace::SampleTrigger {
                node,
                lane,
                placement: Some(placement),
            }),
        }))
    }

    pub(super) fn process_sample(
        &self,
        key: ModuleSampleKey,
        op: SampleEditOp,
        cursor: usize,
    ) -> Result<SongEdit> {
        let smp = crate::param_ops::sampler_module(self.project(), key)
            .context("Sampler module missing")?;
        let sample = self
            .samples()
            .sample(key)
            .context("Load a sample in the Sample Browser first")?;
        let total_frames = sample.frames;
        ensure!(total_frames > 0, "Sample has zero audio frames");
        let (crop_start, crop_end) = smp.crop_bounds(total_frames);
        let sr = sample.sample_rate.max(8_000);

        let mut updated_smp = smp.clone();
        let (new_left, new_right, suffix, summary_detail, reset_viewport) = match op {
            SampleEditOp::Trim => {
                ensure!(
                    smp.is_cropped(total_frames),
                    "Drag the crop flags before trimming to a new WAV"
                );
                let (nl, nr) = trim_sample_buffers(
                    &sample.left,
                    sample.right.as_deref(),
                    crop_start,
                    crop_end,
                )?;
                let trimmed_len = nl.len();
                updated_smp.sample_start = 0;
                updated_smp.sample_end = 0;

                // Remap loop bounds relative to `[crop_start, crop_end)` or disable if outside.
                if updated_smp.loop_mode != SampleLoopMode::Off {
                    let cur_ls = updated_smp.loop_start.min(total_frames.saturating_sub(1));
                    let cur_le = if updated_smp.loop_end == 0 {
                        crop_end
                    } else {
                        updated_smp.loop_end.clamp(cur_ls + 1, total_frames)
                    };
                    let ov_start = cur_ls.max(crop_start);
                    let ov_end = cur_le.min(crop_end);
                    if ov_end > ov_start.saturating_add(MIN_REGION_FRAMES) {
                        updated_smp.loop_start = ov_start - crop_start;
                        updated_smp.loop_end = (ov_end - crop_start).min(trimmed_len);
                    } else {
                        updated_smp.loop_mode = SampleLoopMode::Off;
                        updated_smp.loop_start = 0;
                        updated_smp.loop_end = 0;
                    }
                } else {
                    updated_smp.loop_start = 0;
                    updated_smp.loop_end = 0;
                }

                // Remap slice markers inside `[crop_start, crop_end)` by subtracting `crop_start`.
                let mut remapped: Vec<SampleSlice> = updated_smp
                    .slices
                    .iter()
                    .filter(|s| s.frame >= crop_start && s.frame < crop_end)
                    .map(|s| SampleSlice {
                        frame: s.frame - crop_start,
                        label: s.label.clone(),
                    })
                    .collect();
                normalize_slices(&mut remapped, Some(trimmed_len));
                updated_smp.slices = remapped;

                let dur = format_sample_time(trimmed_len, sr);
                (nl, nr, "trim", format!("Trimmed ({dur})"), true)
            }
            SampleEditOp::Normalize { target_dbfs } => {
                let target_db =
                    target_dbfs.clamp(MIN_NORMALIZE_TARGET_DBFS, MAX_NORMALIZE_TARGET_DBFS);
                let (nl, nr, gain_db) =
                    normalize_sample_buffers(&sample.left, sample.right.as_deref(), target_db)?;
                (
                    nl,
                    nr,
                    "norm",
                    format!("Normalized ({gain_db:+.1} dB → {target_db:.1} dBFS)"),
                    false,
                )
            }
            SampleEditOp::Reverse => {
                let (nl, nr) = reverse_sample_buffers(&sample.left, sample.right.as_deref())?;
                // Reverse crop bounds (preserving uncropped `0, 0` sentinel).
                if crop_start > 0 || crop_end < total_frames {
                    let rev_start = total_frames.saturating_sub(crop_end);
                    let rev_end = total_frames.saturating_sub(crop_start);
                    updated_smp.sample_start = rev_start;
                    updated_smp.sample_end = if rev_end >= total_frames { 0 } else { rev_end };
                }
                // Reverse loop bounds if active.
                if updated_smp.loop_mode != SampleLoopMode::Off {
                    let cur_ls = updated_smp.loop_start.min(total_frames.saturating_sub(1));
                    let cur_le = if updated_smp.loop_end == 0 {
                        crop_end
                    } else {
                        updated_smp.loop_end.clamp(cur_ls + 1, total_frames)
                    };
                    let rev_ls = total_frames.saturating_sub(cur_le);
                    let rev_le = total_frames.saturating_sub(cur_ls);
                    if rev_le > rev_ls {
                        updated_smp.loop_start = rev_ls;
                        updated_smp.loop_end = rev_le;
                    }
                }
                // Reverse labeled slice regions so each marker tracks its reversed hit!
                if !updated_smp.slices.is_empty() {
                    let regions = slice_regions(&updated_smp.slices, 0, total_frames);
                    let mut rev_slices: Vec<SampleSlice> = regions
                        .into_iter()
                        .map(|(_, r_end, lbl)| SampleSlice {
                            frame: total_frames
                                .saturating_sub(r_end)
                                .min(total_frames.saturating_sub(1)),
                            label: lbl.map(str::to_string),
                        })
                        .collect();
                    normalize_slices(&mut rev_slices, Some(total_frames));
                    updated_smp.slices = rev_slices;
                }
                (nl, nr, "rev", "Reversed audio & slices".into(), false)
            }
            SampleEditOp::FadeIn { duration_ms } => {
                let fade_frames = compute_fade_frames_for_cursor(
                    crop_start,
                    crop_end,
                    cursor,
                    sr,
                    duration_ms,
                    true,
                );
                let (nl, nr) = fade_sample_buffers(
                    &sample.left,
                    sample.right.as_deref(),
                    crop_start,
                    crop_end,
                    fade_frames,
                    true,
                )?;
                let dur = format_sample_time(fade_frames, sr);
                (nl, nr, "fadein", format!("Applied {dur} fade-in"), false)
            }
            SampleEditOp::FadeOut { duration_ms } => {
                let fade_frames = compute_fade_frames_for_cursor(
                    crop_start,
                    crop_end,
                    cursor,
                    sr,
                    duration_ms,
                    false,
                );
                let (nl, nr) = fade_sample_buffers(
                    &sample.left,
                    sample.right.as_deref(),
                    crop_start,
                    crop_end,
                    fade_frames,
                    false,
                )?;
                let dur = format_sample_time(fade_frames, sr);
                (nl, nr, "fadeout", format!("Applied {dur} fade-out"), false)
            }
        };

        let new_frames = new_left.len();
        let meta = updated_smp.to_riff_metadata(new_frames, Some(&sample.meta));
        let wav_bytes = encode_wav_with_metadata_bytes(&new_left, new_right.as_deref(), sr, &meta)?;

        let source_stem = smp
            .path
            .as_deref()
            .and_then(|p| Path::new(p).file_stem())
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&sample.name);
        let generated = self.write_processed_wav(source_stem, suffix, &wav_bytes)?;
        let path = generated.decoded().path_label.clone();
        updated_smp.path = Some(path.clone());
        let label = format!("{summary_detail} → {path}");
        let edit = self.sampler_edit(key.rack_id, key.zone_id, key.module_id, |s| {
            *s = updated_smp
        })?;
        Ok(SongEdit::new(vec![edit], label)
            .generated(generated)
            .focus(EditFocus::Processed {
                key,
                frames: new_frames,
                reset: reset_viewport,
            }))
    }

    pub(super) fn plan_sample_op(
        &self,
        workspace: &workspace::Workspace,
        op: SampleSongOp,
    ) -> Result<SongEdit> {
        match op {
            SampleSongOp::SetSamplerRegion {
                rack,
                zone,
                module,
                sample_start,
                sample_end,
                loop_mode,
                loop_start,
                loop_end,
                loop_xfade_ms,
            } => self.edit_sample_region(
                module_sample_key(rack, zone, module),
                RegionChange {
                    sample_start,
                    sample_end,
                    loop_mode,
                    loop_start,
                    loop_end,
                    loop_xfade_ms,
                },
                None,
            ),
            SampleSongOp::SetSamplerSlices {
                rack,
                zone,
                module,
                slices,
            } => self.apply_set_sampler_slices(rack, zone, module, slices),
            SampleSongOp::SliceToRackKit {
                rack,
                zone,
                module,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            } => self.slice_to_kit(
                module_sample_key(rack, zone, module),
                workspace.arrange().step,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            ),
            SampleSongOp::ProcessSample {
                rack,
                zone,
                module,
                edit,
            } => self.process_sample(
                module_sample_key(rack, zone, module),
                edit,
                workspace.sample().cursor_frame(),
            ),
        }
    }
}
