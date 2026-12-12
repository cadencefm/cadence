//! Sample waveform editing and playback.
//! non-destructive crop/loop editing, zero-crossing snapping, transient & equal-grid slicing,
//! active-slice auditioning, one-step Slice-to-Rack-Kit conversion, and lossless RIFF WAV metadata
//! write-back.
use super::*;
use crate::document::CoalesceKey;
use crate::layout::{Deck, DeckKind, Target};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::dsp::{
    default_zero_snap_radius, detect_grid_slices, detect_transient_slices, fade_sample_buffers,
    normalize_sample_buffers, reverse_sample_buffers, slice_regions, snap_to_zero_crossing,
    trim_sample_buffers, MAX_NORMALIZE_TARGET_DBFS, MIN_NORMALIZE_TARGET_DBFS,
};
use cadence_core::rack::{
    module_sample_key, ModuleParam, SampleLoopMode, SamplerModule, MAX_ZONES,
};
use cadence_core::sampler::{
    encode_wav_with_metadata_bytes, normalize_slices, update_wav_riff_metadata_bytes,
    SampleMetadata, SamplePreview, SampleSlice, MAX_SAMPLE_FILE_BYTES, MAX_SAMPLE_SLICES,
};

const MIN_REGION_FRAMES: usize = 16;
pub(crate) const SLICES_REQUIRED: &str =
    "No slice markers yet · split the sample, detect transients or use Equal Grid";

#[derive(Clone, Copy)]
pub(crate) enum SampleRegion {
    Crop,
    Loop,
}

/// Pointer edits use exclusive ends. A loop is constrained by its crop, which
/// can be shorter than the normal handle spacing on imported or trimmed audio.
struct Handles {
    start: Option<usize>,
    end: Option<usize>,
}

impl SampleRegion {
    fn handles(
        self,
        module: &SamplerModule,
        frames: usize,
        start: Option<usize>,
        end: Option<usize>,
        snap: impl Fn(usize, usize, usize) -> usize,
    ) -> Handles {
        if frames == 0 {
            return Handles { start, end };
        }
        let (crop_start, crop_end) = effective_sampler_bounds(module, frames);
        let (lo, hi, current_start, current_end) = match self {
            Self::Crop => (0, frames, crop_start, crop_end),
            Self::Loop => (
                crop_start,
                crop_end,
                module.loop_start,
                if module.loop_end == 0 {
                    crop_end
                } else {
                    module.loop_end
                },
            ),
        };
        let spacing = if frames > MIN_REGION_FRAMES {
            MIN_REGION_FRAMES.min(hi - lo)
        } else {
            1
        };
        let current_start = current_start.clamp(lo, hi - spacing);
        let current_end = current_end.clamp(current_start + spacing, hi);
        let start = start.map(|s| snap(s, lo, current_end - spacing));
        let end = end.map(|e| {
            let min_end = start.unwrap_or(current_start) + spacing;
            // There is no sample at the exclusive end of the file to snap to.
            if e >= frames && hi == frames {
                frames
            } else {
                snap(e, min_end, hi)
            }
        });
        match self {
            Self::Crop => Handles {
                start,
                end: end.map(|e| if e == frames { 0 } else { e }),
            },
            Self::Loop => Handles {
                start,
                end: end.or_else(|| start.map(|_| current_end)),
            },
        }
    }
}

/// Format a frame offset as concise seconds or milliseconds.
pub(crate) fn format_sample_time(frame: usize, sample_rate: u32) -> String {
    if sample_rate == 0 {
        return format!("{frame}f");
    }
    let secs = frame as f64 / f64::from(sample_rate);
    if secs < 1.0 {
        format!("{:.1}ms", secs * 1000.0)
    } else {
        format!("{secs:.3}s")
    }
}

/// Return the effective inclusive-start / exclusive-end crop bounds for `smp` within `total_frames`.
pub(crate) fn effective_sampler_bounds(smp: &SamplerModule, total_frames: usize) -> (usize, usize) {
    if total_frames == 0 {
        return (0, 0);
    }
    let start = smp.sample_start.min(total_frames.saturating_sub(1));
    let end = if smp.sample_end == 0 {
        total_frames
    } else {
        smp.sample_end.clamp(start + 1, total_frames)
    };
    (start, end)
}

/// Find the active slice region index containing `cursor_frame` (or nearest slice before it).
pub(crate) fn active_slice_index_for_cursor(
    regions: &[(usize, usize, Option<&str>)],
    cursor_frame: usize,
) -> Option<usize> {
    if regions.is_empty() {
        return None;
    }
    if let Some(pos) = regions
        .iter()
        .position(|&(s, e, _)| cursor_frame >= s && cursor_frame < e)
    {
        return Some(pos);
    }
    if cursor_frame < regions[0].0 {
        Some(0)
    } else {
        Some(regions.len() - 1)
    }
}

/// Shared SPOT computing the exact frame length applied by `SampleEditOp::FadeIn` /
/// `SampleEditOp::FadeOut` (used identically by both the Offline Edit picker preview and
/// `apply_process_sample` execution).
pub(crate) fn compute_fade_frames_for_cursor(
    crop_start: usize,
    crop_end: usize,
    cursor_frame: usize,
    sample_rate: u32,
    duration_ms: Option<f32>,
    fade_in: bool,
) -> usize {
    let span = crop_end.saturating_sub(crop_start);
    if span == 0 {
        return 0;
    }
    let sr = f64::from(sample_rate.max(8_000));
    if let Some(ms) = duration_ms {
        let raw = ((f64::from(ms.max(0.0)) / 1000.0) * sr).round() as usize;
        return raw.clamp(1, span);
    }
    if cursor_frame > crop_start.saturating_add(MIN_REGION_FRAMES)
        && cursor_frame.saturating_add(MIN_REGION_FRAMES) < crop_end
    {
        return if fade_in {
            cursor_frame.saturating_sub(crop_start).clamp(1, span)
        } else {
            crop_end.saturating_sub(cursor_frame).clamp(1, span)
        };
    }
    let default_100ms = (sr * 0.1).round() as usize;
    let quarter = (span / 4).max(1);
    let min_fade = 32usize.min(span);
    default_100ms.min(quarter).max(min_fade).clamp(1, span)
}

/// Whether a path refers to a `.wav` file (case-insensitive).
pub(crate) fn is_wav_locator(path: Option<&str>) -> bool {
    path.and_then(|p| Path::new(p).extension())
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
}

impl App {
    pub(crate) fn sample_required(&self) -> String {
        let mut message = "Load a sample in the Sample Browser first".to_owned();
        if let Some(key) = self.shortcut_hint(crate::commands::ChordVerb::BrowseSamples) {
            message.push_str(&format!(" · {key} opens the browser"));
        }
        message
    }

    pub(crate) fn sampler_target_for_rack(&self, rack_id: Id) -> Option<(Id, u16, u16)> {
        self.workspace
            .sampler_target_for_rack(self.project(), rack_id)
    }

    /// Currently focused (or visible) `DeckKind::Sample` target, if valid.
    pub(crate) fn focused_sample_target(&self) -> Option<(Id, u16, u16)> {
        self.sample_target_at(None)
    }

    pub(crate) fn sample_target_at(
        &self,
        tile: Option<crate::layout::TileId>,
    ) -> Option<(Id, u16, u16)> {
        match self.workspace.lens_at(DeckKind::Sample, tile)?.target {
            Target::Sample { rack, zone, module } => self
                .sampler_module_at(rack, zone, module)
                .map(|_| (rack, zone, module)),
            _ => None,
        }
    }

    /// Resolve the best Sampler module target in the project for opening or acting on the Sample deck.
    pub(crate) fn resolve_sample_deck_target(&self) -> Option<(Id, u16, u16)> {
        if let Some(t) = self.focused_sample_target() {
            return Some(t);
        }
        if let Some(rack_id) = self
            .active_voice_rack_id()
            .or_else(|| self.selected_voice_rack_id())
        {
            if let Some(t) = self.sampler_target_for_rack(rack_id) {
                return Some(t);
            }
        }
        for r in self.doc.project().voice_racks() {
            if let Some(t) = self.sampler_target_for_rack(r.id) {
                return Some(t);
            }
        }
        None
    }

    /// Immutable reference to the `SamplerModule` at `(rack, zone, module)`.
    pub(crate) fn sampler_module_at(
        &self,
        rack: Id,
        zone: u16,
        module: u16,
    ) -> Option<&SamplerModule> {
        let m = self.voice_patch(rack)?.zone(zone)?.module(module)?;
        match &m.kind {
            ModuleKind::Sampler(smp) => Some(smp),
            _ => None,
        }
    }

    /// Loaded decoded audio buffer for `(rack, zone, module)`, if any.
    pub(crate) fn loaded_sample_for(
        &self,
        rack: Id,
        zone: u16,
        module: u16,
    ) -> Option<Arc<SampleData>> {
        self.rack_sample(module_sample_key(rack, zone, module))
            .cloned()
    }

    /// Open the dedicated Sample / Waveform deck targeting the active/first Sampler
    /// (or the live recording monitor when an audio capture is armed/recording).
    pub(crate) fn open_sample_deck(&mut self) -> Result<Outcome> {
        if let Some((rack, zone, module)) = self.resolve_sample_deck_target() {
            return self.open_sample_deck_for(rack, zone, module);
        }
        self.go_to_deck(Deck::song(DeckKind::Sample))?;
        self.normalize_focus();
        self.feedback.show(
            if self.capture.recording().phase == cadence_core::runtime::CapturePhase::Idle {
                self.sample_required()
            } else {
                "Sample deck · live recording monitor".into()
            },
        );
        Ok(Outcome::default())
    }

    /// Open the dedicated Sample / Waveform deck targeting a specific Sampler module.
    pub(crate) fn open_sample_deck_for(
        &mut self,
        rack: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        ensure!(
            self.sampler_module_at(rack, zone, module).is_some(),
            "Target module is not a Sampler"
        );
        let target = (rack, zone, module);
        let frames = self
            .loaded_sample_for(rack, zone, module)
            .map_or(0, |s| s.frames);
        let start = self
            .sampler_module_at(rack, zone, module)
            .map_or(0, |s| s.sample_start);
        self.go_to_deck(Deck::new(
            DeckKind::Sample,
            Target::Sample { rack, zone, module },
        ))?;
        self.set_selected_rack(RackRef::Rack(rack));
        self.workspace.select_zone(
            self.doc.project(),
            rack,
            crate::workspace::ZoneChoice::Id(zone),
            None,
        );
        self.sync_view();
        self.workspace.open_sample(target, frames, start);
        self.update_sample_deck_status(rack, zone, module);
        Ok(Outcome::default())
    }

    pub(crate) fn update_sample_deck_status(&mut self, instrument: Id, zone: u16, module: u16) {
        let Some(smp) = self.sampler_module_at(instrument, zone, module).cloned() else {
            return;
        };
        let Some(sample) = self.loaded_sample_for(instrument, zone, module) else {
            self.feedback.show(self.sample_required());
            return;
        };
        let frames = sample.frames;
        let cursor = self
            .workspace
            .sample()
            .cursor_frame()
            .min(frames.saturating_sub(1));
        let (start, end) = effective_sampler_bounds(&smp, frames);
        let regions = slice_regions(&smp.slices, start, end);
        let time_str = format_sample_time(cursor, sample.sample_rate);
        let slice_hint = if !smp.slices.is_empty() {
            if let Some(idx) = active_slice_index_for_cursor(&regions, cursor) {
                let lbl = regions[idx]
                    .2
                    .map(|l| format!(" '{l}'"))
                    .unwrap_or_default();
                format!(" · Slice {}/{}{}", idx + 1, regions.len(), lbl)
            } else {
                format!(" · {} slices", smp.slices.len())
            }
        } else {
            String::new()
        };
        let snap = if self.workspace.sample().snap_zero() {
            "ZC"
        } else {
            "FREE"
        };
        self.feedback.show(format!(
            "Sample · {time_str} (f{cursor}){slice_hint} · {snap}"
        ));
    }

    /// Snap `frame` to nearest zero-crossing inside `[min_frame, max_frame]` if `snap_zero` is enabled.
    pub(crate) fn maybe_snap_frame(
        &self,
        sample: &SampleData,
        frame: usize,
        min_frame: usize,
        max_frame: usize,
    ) -> usize {
        let clamped = frame.clamp(min_frame, max_frame);
        if !self.workspace.sample().snap_zero() || sample.frames == 0 {
            return clamped;
        }
        let radius = default_zero_snap_radius(sample.sample_rate);
        snap_to_zero_crossing(
            &sample.left,
            sample.right.as_deref(),
            clamped,
            min_frame,
            max_frame,
            radius,
        )
    }

    /// Jump Sample deck cursor to start (`0`/`gg`) or end (`$`/`G`/`ge`) of the file/crop.
    pub(crate) fn navigate_sample_deck_edge(&mut self, end: bool) {
        let Some((inst, zone, module)) = self.focused_sample_target() else {
            return;
        };
        let Some(sample) = self.loaded_sample_for(inst, zone, module) else {
            return;
        };
        let frames = sample.frames;
        if frames == 0 {
            return;
        }
        self.workspace
            .seek_sample(if end { frames - 1 } else { 0 }, frames);
        self.update_sample_deck_status(inst, zone, module);
    }

    pub(crate) fn seek_sample_frame(&mut self, frame: usize) {
        let Some((rack, zone, module)) = self.focused_sample_target() else {
            return;
        };
        let sample = self.loaded_sample_for(rack, zone, module);
        self.workspace
            .seek_sample(frame, sample.as_ref().map_or(0, |s| s.frames));
        if sample.is_some() {
            self.update_sample_deck_status(rack, zone, module);
        }
    }

    pub(crate) fn seek_sample_slice(&mut self, index: usize) {
        let Some((rack, zone, module)) = self.focused_sample_target() else {
            return;
        };
        if let Some(slice) = self
            .sampler_module_at(rack, zone, module)
            .and_then(|s| s.slices.get(index))
        {
            self.seek_sample_frame(slice.frame);
        }
    }

    pub(crate) fn toggle_sample_snap(&mut self) -> Outcome {
        self.feedback.show(self.workspace.apply_sample_setting(
            crate::workspace::SampleSetting::SnapZero(!self.workspace.sample().snap_zero()),
        ));
        Outcome::default()
    }

    pub(crate) fn sample_deck_browse_assign(&mut self) -> Result<Outcome> {
        let Some((rack, zone, module)) = self.focused_sample_target() else {
            return self.browse_samples();
        };
        self.begin_sample_browser(BrowserTarget::AssignModule {
            rack,
            zone_id: zone,
            module_id: Some(module),
        })
    }

    pub(crate) fn adjust_sample_region(
        &mut self,
        (rack, zone, module): (Id, u16, u16),
        region: SampleRegion,
        start: Option<usize>,
        end: Option<usize>,
        key: CoalesceKey,
    ) -> Result<Outcome> {
        let sampler = self
            .sampler_module_at(rack, zone, module)
            .context("Sampler module missing")?;
        let sample = self.loaded_sample_for(rack, zone, module);
        let handles = region.handles(
            sampler,
            sample.as_ref().map_or(0, |s| s.frames),
            start,
            end,
            |frame, lo, hi| {
                let frame = frame.clamp(lo, hi);
                if !self.input.drag().is_active() && lo < hi {
                    if let Some(buffer) = sample.as_deref() {
                        return self.maybe_snap_frame(buffer, frame, lo, hi);
                    }
                }
                frame
            },
        );
        let coalesce = Some((key, true));
        match region {
            SampleRegion::Crop => self.set_sampler_region_with_coalesce(
                rack,
                zone,
                module,
                handles.start,
                handles.end,
                None,
                None,
                None,
                None,
                coalesce,
            ),
            SampleRegion::Loop => {
                let enable =
                    (sampler.loop_mode == SampleLoopMode::Off).then_some(SampleLoopMode::Forward);
                self.set_sampler_region_with_coalesce(
                    rack,
                    zone,
                    module,
                    None,
                    None,
                    enable,
                    handles.start,
                    handles.end,
                    None,
                    coalesce,
                )
            }
        }
    }

    pub(crate) fn split_sample_at_cursor(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        let sample = self
            .loaded_sample_for(inst, zone, module)
            .with_context(|| self.sample_required())?;
        let frames = sample.frames;
        ensure!(frames > MIN_REGION_FRAMES, "Sample is too short to slice");
        let (start, end) = effective_sampler_bounds(&smp, frames);
        let snapped = self.maybe_snap_frame(
            &sample,
            self.workspace.sample().cursor_frame(),
            start,
            end.saturating_sub(1),
        );
        let mut slices = smp.slices.clone();
        if slices.is_empty() && snapped > start.saturating_add(64) {
            slices.push(SampleSlice::new(start, None));
        }
        if slices.iter().any(|s| s.frame.abs_diff(snapped) <= 8) {
            self.feedback
                .show("A slice marker already sits at the cursor".into());
            return Ok(Outcome::default());
        }
        ensure!(
            slices.len() < MAX_SAMPLE_SLICES,
            "Maximum of {MAX_SAMPLE_SLICES} slice markers reached"
        );
        slices.push(SampleSlice::new(snapped, None));
        let out = self.apply_set_sampler_slices(inst, zone, module, slices)?;
        self.workspace.seek_sample(snapped, frames);
        Ok(out)
    }

    pub(crate) fn delete_sample_slice_at_cursor(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        if smp.slices.is_empty() {
            self.feedback.show("No slice markers to delete".into());
            return Ok(Outcome::default());
        }
        let cursor = self.workspace.sample().cursor_frame();
        // Prefer exact/nearest marker at or before cursor; else nearest marker overall.
        let idx = smp
            .slices
            .iter()
            .enumerate()
            .min_by_key(|(_, s)| s.frame.abs_diff(cursor))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let mut slices = smp.slices.clone();
        let removed = slices.remove(idx);
        let out = self.apply_set_sampler_slices(inst, zone, module, slices)?;
        self.feedback.show(format!(
            "Deleted slice {} (frame {}) · {} remaining",
            idx + 1,
            removed.frame,
            self.sampler_module_at(inst, zone, module)
                .map_or(0, |s| s.slices.len())
        ));
        Ok(out)
    }

    pub(crate) fn clear_sample_slices(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?;
        if smp.slices.is_empty() {
            self.feedback.show("No slice markers to clear".into());
            return Ok(Outcome::default());
        }
        self.apply_set_sampler_slices(inst, zone, module, Vec::new())
    }

    pub(crate) fn auto_slice_transients(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        let sample = self
            .loaded_sample_for(inst, zone, module)
            .with_context(|| self.sample_required())?;
        let (start, end) = effective_sampler_bounds(&smp, sample.frames);
        let frames = detect_transient_slices(
            &sample.left,
            sample.right.as_deref(),
            sample.sample_rate,
            start,
            end,
            self.workspace.sample().sensitivity(),
            self.workspace.sample().min_gap_ms(),
            MAX_SAMPLE_SLICES,
        );
        let slices: Vec<SampleSlice> = frames
            .into_iter()
            .map(|f| SampleSlice::new(f, None))
            .collect();
        let count = slices.len();
        let out = self.apply_set_sampler_slices(inst, zone, module, slices)?;
        self.feedback.show(format!(
            "Auto-sliced {count} transient{} (sens {:.0}%, gap {:.0}ms) · ready to convert to a Rack Kit",
            if count == 1 { "" } else { "s" },
            self.workspace.sample().sensitivity() * 100.0,
            self.workspace.sample().min_gap_ms()
        ));
        Ok(out)
    }

    pub(crate) fn auto_slice_grid(&mut self, inst: Id, zone: u16, module: u16) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        let sample = self
            .loaded_sample_for(inst, zone, module)
            .with_context(|| self.sample_required())?;
        let (start, end) = effective_sampler_bounds(&smp, sample.frames);
        let divs = self.workspace.sample().grid_divisions();
        let frames = detect_grid_slices(
            start,
            end,
            divs,
            &sample.left,
            sample.right.as_deref(),
            sample.sample_rate,
            self.workspace.sample().snap_zero(),
        );
        let slices: Vec<SampleSlice> = frames
            .into_iter()
            .map(|f| SampleSlice::new(f, None))
            .collect();
        let count = slices.len();
        let out = self.apply_set_sampler_slices(inst, zone, module, slices)?;
        self.feedback.show(format!(
            "Grid-sliced into {count} equal region{} · ready to convert to a Rack Kit",
            if count == 1 { "" } else { "s" }
        ));
        Ok(out)
    }

    pub(crate) fn begin_rename_active_slice(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        ensure!(
            !smp.slices.is_empty(),
            "Add a slice marker before renaming it"
        );
        let frames = self
            .loaded_sample_for(inst, zone, module)
            .map_or(usize::MAX, |s| s.frames);
        let (start, end) = effective_sampler_bounds(&smp, frames);
        let regions = slice_regions(&smp.slices, start, end);
        let active_region =
            active_slice_index_for_cursor(&regions, self.workspace.sample().cursor_frame())
                .unwrap_or(0);
        let target_frame = regions[active_region].0;
        let slice_index = smp
            .slices
            .iter()
            .position(|s| s.frame == target_frame)
            .unwrap_or(0);
        let current = smp.slices[slice_index].label.clone().unwrap_or_default();
        self.begin_sample_slice_label_input(inst, zone, module, slice_index, current)
    }

    pub(crate) fn audition_active_sample_slice(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        let sample = self
            .loaded_sample_for(inst, zone, module)
            .with_context(|| self.sample_required())?;
        let (start, end) = effective_sampler_bounds(&smp, sample.frames);
        let regions = slice_regions(&smp.slices, start, end);
        let (a_start, a_end, label) = if let Some(idx) =
            active_slice_index_for_cursor(&regions, self.workspace.sample().cursor_frame())
        {
            let (s, e, lbl) = regions[idx];
            let name = lbl
                .map(str::to_string)
                .unwrap_or_else(|| format!("Slice {}", idx + 1));
            (s, e, name)
        } else {
            (start, end, "Sample".into())
        };
        let dur_ms =
            (a_end.saturating_sub(a_start) as f64 / f64::from(sample.sample_rate.max(1))) * 1000.0;
        let target = preview::PreviewAuditionTarget::SampleSlice {
            rack_id: inst,
            zone_id: zone,
            module_id: module,
            start_frame: a_start,
            end_frame: a_end,
        };
        self.toggle_sample_preview(
            target,
            SamplePreview::region(sample, a_start, a_end),
            format!("{label} ({dur_ms:.0}ms)"),
        )
    }

    pub(crate) fn handle_sample_deck_enter(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        if self.loaded_sample_for(inst, zone, module).is_none() {
            return self.begin_sample_browser(BrowserTarget::AssignModule {
                rack: inst,
                zone_id: zone,
                module_id: Some(module),
            });
        }
        match self.workspace.sample().toolbar_field() {
            SampleToolbarField::SnapZero => Ok(self.toggle_sample_snap()),
            SampleToolbarField::Cursor => {
                if self
                    .sampler_module_at(inst, zone, module)
                    .is_some_and(|s| !s.slices.is_empty())
                {
                    self.begin_rename_active_slice(inst, zone, module)
                } else {
                    self.audition_active_sample_slice(inst, zone, module)
                }
            }
            SampleToolbarField::LoopXfade => {
                let addr = ParamRef::Module {
                    rack: inst,
                    zone,
                    module,
                    param: ModuleParam::LoopXfade,
                };
                self.begin_param_value_input(addr, String::new())
            }
            field @ (SampleToolbarField::Sensitivity
            | SampleToolbarField::MinGap
            | SampleToolbarField::GridDivisions) => self.begin_sample_toolbar_value_input(field),
        }
    }

    /// Scalar adjustment (fine or coarse, with undo coalescing) on the Sample deck.
    pub(crate) fn nudge_sample_deck(
        &mut self,
        dir: i8,
        coarse: bool,
        repeat: bool,
    ) -> Result<Outcome> {
        let Some((inst, zone, module)) = self.focused_sample_target() else {
            return Ok(Outcome::default());
        };
        match self.workspace.sample().toolbar_field() {
            SampleToolbarField::SnapZero if repeat => Ok(Outcome::default()),
            SampleToolbarField::Sensitivity
            | SampleToolbarField::MinGap
            | SampleToolbarField::GridDivisions
            | SampleToolbarField::SnapZero => {
                if let Some(value) = self.workspace.sample().nudged_setting(dir, coarse) {
                    self.feedback
                        .show(self.workspace.apply_sample_setting(value));
                }
                Ok(Outcome::default())
            }
            SampleToolbarField::LoopXfade => {
                let smp = self
                    .sampler_module_at(inst, zone, module)
                    .context("Sampler module missing")?;
                let step = if coarse { 5.0 } else { 1.0 };
                let (min, max) = ModuleParam::LoopXfade.range();
                let sign = if dir < 0 { -1.0 } else { 1.0 };
                let next = (smp.loop_xfade_ms + sign * step).clamp(min, max);
                self.commit_sampler_edit(
                    inst,
                    zone,
                    module,
                    |s| s.loop_xfade_ms = next,
                    format!("Loop crossfade → {next:.1}ms"),
                    Some((
                        CoalesceKey::SampleLoopXfade {
                            rack: inst,
                            zone,
                            module,
                        },
                        repeat,
                    )),
                )
            }
            SampleToolbarField::Cursor => {
                self.nudge_active_slice_marker(inst, zone, module, dir, coarse, repeat)
            }
        }
    }

    fn nudge_active_slice_marker(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
        dir: i8,
        coarse: bool,
        repeat: bool,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        let Some(sample) = self.loaded_sample_for(inst, zone, module) else {
            self.feedback.show(self.sample_required());
            return Ok(Outcome::default());
        };
        if smp.slices.is_empty() {
            self.feedback
                .show("Add a slice marker before moving it".into());
            return Ok(Outcome::default());
        }
        let frames = sample.frames;
        let (vs, ve) = self.workspace.sample().window(frames);
        let vis = ve.saturating_sub(vs).max(1);
        let step = if coarse {
            (vis / 25).max(MIN_REGION_FRAMES)
        } else {
            (vis / 200).max(1)
        };
        let cursor = self.workspace.sample().cursor_frame();
        let idx = smp
            .slices
            .iter()
            .enumerate()
            .min_by_key(|(_, s)| s.frame.abs_diff(cursor))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let cur_frame = smp.slices[idx].frame;
        let target_frame = if dir < 0 {
            cur_frame.saturating_sub(step)
        } else {
            cur_frame.saturating_add(step)
        };
        self.move_sample_slice_to_frame(
            inst,
            zone,
            module,
            idx,
            target_frame,
            self.workspace.sample().snap_zero() && !repeat,
            true,
            Some((
                CoalesceKey::SampleSliceMove {
                    rack: inst,
                    zone,
                    module,
                    index: idx,
                },
                repeat,
            )),
        )
    }

    /// Single-point-of-truth slice marker clamping (`±16` frame minimum spacing against crop bounds
    /// and adjacent slice markers, optional zero-crossing snap, cursor/viewport follow,
    /// `normalize_slices`, and optional Undo coalescing).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn move_sample_slice_to_frame(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
        index: usize,
        frame: usize,
        snap_zero: bool,
        skip_noop: bool,
        coalesce: Option<(CoalesceKey, bool)>,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        if index >= smp.slices.len() {
            return Ok(Outcome::default());
        }
        let sample = self.loaded_sample_for(inst, zone, module);
        let frames = sample.as_ref().map_or(0, |s| s.frames);
        let sr = sample.as_ref().map_or(0, |s| s.sample_rate);
        let (start, end) = if frames > 0 {
            effective_sampler_bounds(&smp, frames)
        } else {
            (smp.sample_start, usize::MAX)
        };
        let min_f = if index == 0 {
            start
        } else {
            smp.slices[index - 1]
                .frame
                .saturating_add(MIN_REGION_FRAMES)
        };
        let max_f = if index + 1 < smp.slices.len() {
            smp.slices[index + 1]
                .frame
                .saturating_sub(MIN_REGION_FRAMES)
        } else if frames > 0 {
            end.saturating_sub(MIN_REGION_FRAMES)
        } else {
            usize::MAX
        };
        if min_f > max_f {
            return Ok(Outcome::default());
        }
        let raw_next = frame.clamp(min_f, max_f);
        let next_frame = if snap_zero {
            sample.as_ref().map_or(raw_next, |buf| {
                self.maybe_snap_frame(buf, raw_next, min_f, max_f)
            })
        } else {
            raw_next
        };
        if skip_noop && next_frame == smp.slices[index].frame {
            return Ok(Outcome::default());
        }
        let time_str = format_sample_time(next_frame, sr);
        let frames_opt = (frames > 0).then_some(frames);
        let out = self.commit_sampler_edit(
            inst,
            zone,
            module,
            |s| {
                if let Some(sl) = s.slices.get_mut(index) {
                    sl.frame = next_frame;
                }
                normalize_slices(&mut s.slices, frames_opt);
            },
            format!("Moved slice {} → {time_str} (f{next_frame})", index + 1),
            coalesce,
        )?;
        self.workspace.seek_sample(next_frame, frames);
        Ok(out)
    }

    /// Universal reset (`0` or `Alt+Click`) on the Sample deck.
    pub(crate) fn reset_sample_deck_focused(&mut self) -> Result<Outcome> {
        let Some((inst, zone, module)) = self.focused_sample_target() else {
            return Ok(Outcome::default());
        };
        match self.workspace.sample().toolbar_field() {
            SampleToolbarField::Sensitivity
            | SampleToolbarField::MinGap
            | SampleToolbarField::GridDivisions
            | SampleToolbarField::SnapZero => {
                if let Some(value) = self.workspace.sample().default_setting() {
                    self.feedback
                        .show(self.workspace.apply_sample_setting(value));
                }
                Ok(Outcome::default())
            }
            SampleToolbarField::LoopXfade => self.apply_set_sampler_region(
                inst,
                zone,
                module,
                None,
                None,
                None,
                None,
                None,
                Some(4.0),
            ),
            SampleToolbarField::Cursor => self.apply_set_sampler_region(
                inst,
                zone,
                module,
                Some(0),
                Some(0),
                Some(SampleLoopMode::Off),
                Some(0),
                Some(0),
                None,
            ),
        }
    }

    /// Helper mutating a single `SamplerModule` inside a Voice Rack's `RackPatch`
    /// through the validated `Document::commit` pipeline.
    pub(crate) fn commit_sampler_edit(
        &mut self,
        rack_id: Id,
        zone: u16,
        module: u16,
        mutate: impl FnOnce(&mut SamplerModule),
        label: String,
        coalesce: Option<(CoalesceKey, bool)>,
    ) -> Result<Outcome> {
        let mut voice = self
            .voice_patch(rack_id)
            .context("Sound Rack missing")?
            .clone();
        let z = voice.zone_mut(zone).context("Rack zone missing")?;
        let m = z.module_mut(module).context("Rack module missing")?;
        match &mut m.kind {
            ModuleKind::Sampler(smp) => mutate(smp),
            _ => bail!("Module {} is not a Sampler", m.name),
        }
        let edits = vec![Edit::UpdateRackVoice { id: rack_id, voice }];
        match coalesce {
            Some((key, merge)) => self.commit_coalesced(edits, label, key, merge),
            None => self.commit(edits, label),
        }
    }

    /// Execute `Action::SetSamplerRegion`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_set_sampler_region(
        &mut self,
        instrument: Id,
        zone: u16,
        module: u16,
        sample_start: Option<usize>,
        sample_end: Option<usize>,
        loop_mode: Option<SampleLoopMode>,
        loop_start: Option<usize>,
        loop_end: Option<usize>,
        loop_xfade_ms: Option<f32>,
    ) -> Result<Outcome> {
        self.set_sampler_region_with_coalesce(
            instrument,
            zone,
            module,
            sample_start,
            sample_end,
            loop_mode,
            loop_start,
            loop_end,
            loop_xfade_ms,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn set_sampler_region_with_coalesce(
        &mut self,
        instrument: Id,
        zone: u16,
        module: u16,
        sample_start: Option<usize>,
        sample_end: Option<usize>,
        loop_mode: Option<SampleLoopMode>,
        loop_start: Option<usize>,
        loop_end: Option<usize>,
        loop_xfade_ms: Option<f32>,
        coalesce: Option<(CoalesceKey, bool)>,
    ) -> Result<Outcome> {
        if let Some(ms) = loop_xfade_ms {
            ModuleParam::LoopXfade.validate_native(ms)?;
        }
        let (frames, sr) = self
            .loaded_sample_for(instrument, zone, module)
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
        self.commit_sampler_edit(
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
                if let Some(lm) = loop_mode {
                    smp.loop_mode = lm;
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
                if let Some(xf) = loop_xfade_ms {
                    smp.loop_xfade_ms = xf;
                }
            },
            label,
            coalesce,
        )
    }

    /// Execute `Action::SetSamplerSlices`.
    pub(crate) fn apply_set_sampler_slices(
        &mut self,
        instrument: Id,
        zone: u16,
        module: u16,
        slices: Vec<SampleSlice>,
    ) -> Result<Outcome> {
        let frames = self
            .loaded_sample_for(instrument, zone, module)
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
        self.commit_sampler_edit(
            instrument,
            zone,
            module,
            |smp| smp.slices = normalized,
            label,
            None,
        )
    }

    /// Execute `Action::SliceToRackKit` in a single atomic undoable transaction.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_slice_to_rack_kit(
        &mut self,
        rack_id: Id,
        zone: u16,
        module: u16,
        replace_existing: bool,
        create_node: bool,
        choke_group: Option<u8>,
        kit_name: Option<String>,
    ) -> Result<Outcome> {
        let source_rack = self
            .voice_rack(rack_id)
            .context("Source Sound Rack missing")?
            .clone();
        let source_smp = self
            .sampler_module_at(rack_id, zone, module)
            .context("Source Sampler module missing")?
            .clone();
        let sample = self
            .loaded_sample_for(rack_id, zone, module)
            .context("Load a sample before slicing to a Rack kit")?;
        ensure!(!source_smp.slices.is_empty(), "{SLICES_REQUIRED}");
        let frames = sample.frames;
        let (crop_start, crop_end) = effective_sampler_bounds(&source_smp, frames);
        let regions = slice_regions(&source_smp.slices, crop_start, crop_end);
        let pad_count = regions.len().min(MAX_ZONES);
        ensure!(pad_count > 0, "Sample has no playable slice regions");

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

        let mut edits = Vec::new();
        let project = self.doc.project();
        let mut id_count = 0usize;
        if !replace_existing {
            id_count += 1; // unified Voice Rack
        }
        if create_node {
            id_count += 3; // node + lane + placement
        }
        let ids = self.doc.fresh_ids(id_count)?;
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

            // Build a musically timed sequential chromatic slice node (C2 = MIDI 36 + i).
            let crop_span = crop_end.saturating_sub(crop_start).max(1);
            let step_secs = project.bpm.step_seconds();
            let crop_secs = crop_span as f64 / f64::from(sample.sample_rate.max(1));
            let raw_steps = (crop_secs / step_secs).round() as usize;
            let spb = project.time_signature.steps_per_bar().max(1);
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
                .clamp(1, material::MAX_LITERAL_STEPS);
            let mut occupied = vec![false; pat_len];

            // Place each slice at its proportional musical step (resolving collisions forward).
            let mut last_step: Option<usize> = None;
            let mut placed_steps: Vec<(usize, usize)> = Vec::with_capacity(pad_count);
            for (i, &(r_start, _, _)) in regions.iter().take(pad_count).enumerate() {
                let rel = (r_start.saturating_sub(crop_start)) as f64 / crop_span as f64;
                let ideal = (rel * pat_len as f64).round() as usize;
                let step_idx = match last_step {
                    None => ideal.min(pat_len - 1),
                    Some(prev) => ideal.max(prev + 1).min(pat_len - 1),
                };
                if occupied[step_idx] {
                    // Fallback: tightly pack remaining slices if crowded near the end.
                    if let Some(free) = occupied.iter().position(|&used| !used) {
                        placed_steps.push((free, i));
                        occupied[free] = true;
                        last_step = Some(free);
                    }
                } else {
                    placed_steps.push((step_idx, i));
                    occupied[step_idx] = true;
                    last_step = Some(step_idx);
                }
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
                let midi = (36usize + slice_i).min(127) as u8;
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
            let start_step = bar_map.snap_bar_down(u64::from(self.workspace.arrange().step)) as u32;
            let bar_spb = bar_map.bar_at_step(u64::from(start_step)).length_steps;
            let length_steps = (pat_len as u32).max(bar_spb).div_ceil(bar_spb) * bar_spb;
            let needed_bars = bar_map.bars_covering(u64::from(start_step + length_steps));
            if needed_bars > project.bars.get() && needed_bars <= material::MAX_BARS {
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

        let truncation = if regions.len() > MAX_ZONES {
            format!(" (capped from {} to {MAX_ZONES} zones)", regions.len())
        } else {
            String::new()
        };
        let label = match created_node {
            Some((_, _, _, pat_len)) => format!(
                "Sliced {pad_count} regions → '{rack_display_name}' ({pad_count} zones + {pat_len}-step node){truncation}"
            ),
            None => format!("Sliced {pad_count} regions → '{rack_display_name}' ({pad_count} zones){truncation}"),
        };

        let mut out = self.commit(edits, label)?;
        self.sync_loaded_samples();
        out.samples_changed = true;
        if let Some((node_id, lane_id, placement_id, _)) = created_node {
            self.workspace
                .focus_block(lane_id, placement_id, Some(node_id));
        }
        self.set_selected_rack(RackRef::Rack(target_rack_id));
        self.open_rack(RackRef::Rack(target_rack_id))?;
        self.select_zone_index(target_rack_id, 0, Some(RackTab::Zones));
        Ok(out)
    }

    /// Execute `Action::WriteSampleRiffMetadata`: losslessly rewrite RIFF `inst`/`smpl`/`cue `/`LIST/adtl/labl`
    /// chunks inside the source WAV file via `HostIo` without touching audio PCM/compressed frames.
    pub(crate) fn apply_write_sample_riff_metadata(
        &mut self,
        instrument: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(instrument, zone, module)
            .context("Sampler module missing")?
            .clone();
        let locator = smp
            .path
            .as_deref()
            .context("Sampler has no audio file assigned")?;
        let sample = self
            .loaded_sample_for(instrument, zone, module)
            .context("Sample is not loaded")?;
        let resolved = sample.resolved_path.clone();
        ensure!(
            is_wav_locator(Some(locator))
                || resolved
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("wav")),
            "RIFF cue/loop metadata can only be written to WAV files (not '{}')",
            resolved
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(locator)
        );
        let existing = self
            .io
            .read_bounded(&resolved, MAX_SAMPLE_FILE_BYTES)
            .with_context(|| format!("Failed reading WAV '{}'", resolved.display()))?;
        let base_meta = Some(&sample.meta);
        let meta: SampleMetadata = smp.to_riff_metadata(sample.frames, base_meta);
        let updated =
            update_wav_riff_metadata_bytes(&existing, sample.sample_rate, sample.frames, &meta)?;
        self.io
            .write_atomic(&resolved, MAX_SAMPLE_FILE_BYTES, &updated)
            .with_context(|| format!("Failed writing WAV metadata to '{}'", resolved.display()))?;

        // Invalidate cached decode and refresh sample bank so `sample.metadata` reflects the written chunks.
        self.assets.invalidate_samples();
        self.sync_loaded_samples();
        let fname = resolved
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(locator);
        self.feedback.show(format!(
            "Wrote RIFF metadata to '{fname}' ({} slice{} · loop {})",
            meta.slices.len(),
            if meta.slices.len() == 1 { "" } else { "s" },
            meta.loop_mode.label()
        ));
        Ok(Outcome {
            samples_changed: true,
            ..Outcome::default()
        })
    }

    /// Execute `Action::ProcessSample`: apply an offline WAV transform (`Trim`, `Normalize`,
    /// `Reverse`, `FadeIn`, `FadeOut`), write a brand-new portable WAV under `samples/` via
    /// `HostIo::write_atomic`, and switch the `SamplerModule` in ONE atomic undoable commit
    /// so `u` (Undo) instantaneously restores the original source WAV, crop, loop, and slices.
    pub(crate) fn apply_process_sample(
        &mut self,
        instrument: Id,
        zone: u16,
        module: u16,
        op: SampleEditOp,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(instrument, zone, module)
            .context("Sampler module missing")?
            .clone();
        let sample = self
            .loaded_sample_for(instrument, zone, module)
            .with_context(|| self.sample_required())?;
        let total_frames = sample.frames;
        ensure!(total_frames > 0, "Sample has zero audio frames");
        let (crop_start, crop_end) = effective_sampler_bounds(&smp, total_frames);
        let sr = sample.sample_rate.max(8_000);

        let mut updated_smp = smp.clone();
        let (new_left, new_right, suffix, summary_detail, reset_viewport) = match op {
            SampleEditOp::Trim => {
                ensure!(
                    crop_start > 0 || crop_end < total_frames,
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
                    self.workspace.sample().cursor_frame(),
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
                    self.workspace.sample().cursor_frame(),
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
        let (rel_path, abs_path) =
            self.unique_sample_paths("samples", &format!("{source_stem}-{suffix}"), suffix)?;
        self.io
            .write_atomic(&abs_path, MAX_SAMPLE_FILE_BYTES, &wav_bytes)
            .with_context(|| format!("Writing processed WAV '{}'", abs_path.display()))?;

        let decoded = self
            .assets
            .register_wav(
                self.io.as_ref(),
                self.doc.asset_base(),
                &abs_path,
                &rel_path,
            )
            .with_context(|| format!("Loading processed WAV '{rel_path}'"))?;

        updated_smp.path = Some(rel_path.clone());
        let label = format!("{summary_detail} → {rel_path}");
        let mut out =
            self.commit_sampler_edit(instrument, zone, module, |s| *s = updated_smp, label, None)?;
        self.assets
            .install_decoded(module_sample_key(instrument, zone, module), decoded);
        if self.focused_sample_target() == Some((instrument, zone, module)) {
            if reset_viewport {
                self.workspace.restart_sample();
            } else {
                self.workspace.reconcile_sample_length(new_frames);
            }
        }
        out.samples_changed = true;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::rack::{ModuleKindTag, RackPatch};

    #[test]
    fn loop_handles_fit_inside_a_crop_shorter_than_the_handle_spacing() {
        let sampler = SamplerModule {
            sample_start: 100,
            sample_end: 104,
            ..SamplerModule::default()
        };
        let bounds = SampleRegion::Loop.handles(&sampler, 1024, Some(102), Some(103), usize::clamp);
        assert_eq!((bounds.start, bounds.end), (Some(100), Some(104)));
    }

    #[test]
    fn sampler_crossfade_uses_the_same_domain_for_region_edits_and_nudges() {
        let mut project = Project::demo();
        let rack = project.voice_racks().next().unwrap().id;
        let voice = RackPatch::default_sampler();
        let zone = voice.zones[0].id;
        let module = voice.zones[0]
            .modules
            .iter()
            .find(|m| m.kind.tag() == ModuleKindTag::Sampler)
            .unwrap()
            .id;
        project
            .apply(Edit::UpdateRackVoice { id: rack, voice })
            .unwrap();
        let mut app = App::new_in_memory(project, "sample-crossfade.json".into()).unwrap();
        app.open_sample_deck_for(rack, zone, module).unwrap();
        let set = |app: &mut App, ms| {
            app.apply_set_sampler_region(rack, zone, module, None, None, None, None, None, Some(ms))
        };
        let (_, max) = ModuleParam::LoopXfade.range();
        set(&mut app, max - 1.).unwrap();
        app.workspace
            .select_sample_field(SampleToolbarField::LoopXfade.index());
        app.nudge_sample_deck(1, true, false).unwrap();
        assert_eq!(
            app.sampler_module_at(rack, zone, module)
                .unwrap()
                .loop_xfade_ms,
            max
        );
        for rejected in [-1., max + 1., f32::NAN, f32::INFINITY] {
            assert!(set(&mut app, rejected).is_err());
            assert_eq!(
                app.sampler_module_at(rack, zone, module)
                    .unwrap()
                    .loop_xfade_ms,
                max
            );
        }
    }
}
