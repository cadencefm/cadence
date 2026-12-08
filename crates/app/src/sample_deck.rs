//! Dedicated Sample / Waveform Deck (`gw`, `DeckKind::Sample`):
//! non-destructive crop/loop editing, zero-crossing snapping, transient & equal-grid slicing,
//! active-slice auditioning, one-step Slice-to-Rack-Kit conversion, and lossless RIFF WAV metadata
//! write-back.
use super::*;
use crate::document::CoalesceKey;
use crate::layout::{Deck, DeckKind, Target};
use cadence_core::dsp::{
    default_zero_snap_radius, detect_grid_slices, detect_transient_slices, fade_sample_buffers,
    normalize_sample_buffers, reverse_sample_buffers, slice_regions, snap_to_zero_crossing,
    trim_sample_buffers, DEFAULT_NORMALIZE_TARGET_DBFS, MAX_NORMALIZE_TARGET_DBFS,
    MIN_NORMALIZE_TARGET_DBFS,
};
use cadence_core::rack::{module_sample_key, SampleLoopMode, SamplerModule, MAX_ZONES};
use cadence_core::sampler::{
    encode_wav_with_metadata_bytes, normalize_slices, update_wav_riff_metadata_bytes,
    SampleMetadata, SamplePreview, SampleSlice, MAX_SAMPLE_FILE_BYTES, MAX_SAMPLE_SLICES,
};

pub(crate) const SAMPLE_ZOOM_MIN: f32 = 1.0;
pub(crate) const SAMPLE_ZOOM_MAX: f32 = 128.0;
pub(crate) const SAMPLE_MIN_VISIBLE_FRAMES: usize = 32;

/// Single point of truth for the Sample deck's visible frame window `[start, end)`.
/// Applies 10% horizontal scrolloff so scrubbing glides smoothly and zooming keeps the
/// edit cursor visible inside the viewport.
pub(crate) fn sample_deck_window(
    cursor_frame: usize,
    total_frames: usize,
    zoom: f32,
    prev_start: usize,
) -> (usize, usize) {
    if total_frames == 0 {
        return (0, 0);
    }
    let clamped_zoom = zoom.clamp(SAMPLE_ZOOM_MIN, SAMPLE_ZOOM_MAX);
    let min_vis = SAMPLE_MIN_VISIBLE_FRAMES.min(total_frames);
    let vis = ((total_frames as f64) / f64::from(clamped_zoom))
        .round()
        .clamp(min_vis as f64, total_frames as f64) as usize;
    if vis >= total_frames {
        return (0, total_frames);
    }
    let max_start = total_frames - vis;
    let cursor = cursor_frame.min(total_frames.saturating_sub(1));
    let mut start = prev_start.min(max_start);
    let margin = (vis / 10).min(vis / 3);
    if cursor < start.saturating_add(margin) {
        start = cursor.saturating_sub(margin);
    } else if cursor >= start.saturating_add(vis).saturating_sub(margin) {
        start = cursor
            .saturating_add(margin)
            .saturating_add(1)
            .saturating_sub(vis);
    }
    start = start.min(max_start);
    (start, (start + vis).min(total_frames))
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
    if cursor_frame > crop_start.saturating_add(16) && cursor_frame.saturating_add(16) < crop_end {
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
    /// Locate a Sampler module `(instrument, zone, module)` inside `instrument_id`,
    /// preferring the focused Rack Panel/Patchbay module if it is a Sampler, else the
    /// active zone's first Sampler, else the first Sampler in any zone.
    pub(crate) fn sampler_target_for_instrument(
        &self,
        instrument_id: Id,
    ) -> Option<(Id, u16, u16)> {
        let inst = self.instrument(instrument_id)?;
        let z_idx = self.active_zone_index(&inst.rack);
        if let Some(zone) = inst.rack.zones.get(z_idx) {
            if let Some(focused_mod) = self.focused_rack_module_id(&inst.rack) {
                if zone
                    .module(focused_mod)
                    .is_some_and(|m| matches!(m.kind, ModuleKind::Sampler(_)))
                {
                    return Some((instrument_id, zone.id, focused_mod));
                }
            }
            if let Some(m) = zone
                .modules
                .iter()
                .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            {
                return Some((instrument_id, zone.id, m.id));
            }
        }
        inst.rack
            .sampler_modules()
            .next()
            .map(|(z_id, _, m_id, _)| (instrument_id, z_id, m_id))
    }

    /// Currently focused (or visible) `DeckKind::Sample` target, if valid.
    pub(crate) fn focused_sample_target(&self) -> Option<(Id, u16, u16)> {
        let extract = |deck: &Deck| match deck.target {
            Target::Sample {
                instrument,
                zone,
                module,
            } => self
                .sampler_module_at(instrument, zone, module)
                .map(|_| (instrument, zone, module)),
            _ => None,
        };
        if let Some(deck) = self.layout.focused() {
            if let Some(t) = extract(deck) {
                return Some(t);
            }
        }
        if let Some(deck) = self.layout.working() {
            if let Some(t) = extract(deck) {
                return Some(t);
            }
        }
        self.layout.pinned().iter().find_map(extract)
    }

    /// Resolve the best Sampler module target in the project for opening or acting on the Sample deck.
    pub(crate) fn resolve_sample_deck_target(&self) -> Option<(Id, u16, u16)> {
        if let Some(t) = self.focused_sample_target() {
            return Some(t);
        }
        if let Some(inst_id) = self.active_instrument().or(self.selected_instrument) {
            if let Some(t) = self.sampler_target_for_instrument(inst_id) {
                return Some(t);
            }
        }
        for inst in &self.doc.project().instruments {
            if let Some(t) = self.sampler_target_for_instrument(inst.id) {
                return Some(t);
            }
        }
        None
    }

    /// Immutable reference to the `SamplerModule` at `(instrument, zone, module)`.
    pub(crate) fn sampler_module_at(
        &self,
        instrument: Id,
        zone: u16,
        module: u16,
    ) -> Option<&SamplerModule> {
        let m = self
            .instrument(instrument)?
            .rack
            .zone(zone)?
            .module(module)?;
        match &m.kind {
            ModuleKind::Sampler(smp) => Some(smp),
            _ => None,
        }
    }

    /// Loaded decoded audio buffer for `(instrument, zone, module)`, if any.
    pub(crate) fn loaded_sample_for(
        &self,
        instrument: Id,
        zone: u16,
        module: u16,
    ) -> Option<Arc<SampleData>> {
        self.assets
            .samples
            .get(&module_sample_key(instrument, zone, module))
            .cloned()
    }

    /// Open the dedicated Sample / Waveform deck (`gw`) targeting the active/first Sampler
    /// (or the live recording monitor when an audio capture is armed/recording).
    pub(crate) fn open_sample_deck(&mut self) -> Result<Outcome> {
        if let Some((instrument, zone, module)) = self.resolve_sample_deck_target() {
            return self.open_sample_deck_for(instrument, zone, module);
        }
        if self.recording.phase != cadence_core::runtime::CapturePhase::Idle {
            self.go_to_deck(Deck::song(DeckKind::Sample));
            self.normalize_focus();
            self.status = "Sample deck · live recording monitor".into();
            return Ok(Outcome::default());
        }
        anyhow::bail!(
            "No Sampler instrument in project · press B to browse samples or n to create a Sampler"
        )
    }

    /// Open the dedicated Sample / Waveform deck (`gw`) targeting a specific Sampler module.
    pub(crate) fn open_sample_deck_for(
        &mut self,
        instrument: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        ensure!(
            self.sampler_module_at(instrument, zone, module).is_some(),
            "Target module is not a Sampler"
        );
        self.selected_instrument = Some(instrument);
        if let Some(inst) = self.instrument(instrument) {
            if let Some(z_idx) = inst.rack.zones.iter().position(|z| z.id == zone) {
                self.rack_ui.zone_cursor = z_idx;
            }
        }
        let target = (instrument, zone, module);
        let frames = self
            .loaded_sample_for(instrument, zone, module)
            .map_or(0, |s| s.frames);
        if self.sample_ui.last_target != Some(target) {
            self.sample_ui.last_target = Some(target);
            let start = self
                .sampler_module_at(instrument, zone, module)
                .map_or(0, |s| s.sample_start);
            self.sample_ui.cursor_frame = if frames > 0 { start.min(frames - 1) } else { 0 };
            self.sample_ui.zoom = 1.0;
            self.sample_ui.view_start_frame = 0;
        }
        self.go_to_deck(Deck::new(
            DeckKind::Sample,
            Target::Sample {
                instrument,
                zone,
                module,
            },
        ));
        self.update_sample_deck_status(instrument, zone, module);
        Ok(Outcome::default())
    }

    pub(crate) fn update_sample_deck_status(&mut self, instrument: Id, zone: u16, module: u16) {
        let Some(smp) = self.sampler_module_at(instrument, zone, module).cloned() else {
            return;
        };
        let Some(sample) = self.loaded_sample_for(instrument, zone, module) else {
            self.status = "Sample deck (no file loaded) · B browse samples".into();
            return;
        };
        let frames = sample.frames;
        let cursor = self.sample_ui.cursor_frame.min(frames.saturating_sub(1));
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
        let snap = if self.sample_ui.snap_zero {
            "ZC"
        } else {
            "FREE"
        };
        self.status = format!(
            "Sample · {time_str} (f{cursor}){slice_hint} · {snap} · e edit · E wav ops · A play · K kit"
        );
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
        if !self.sample_ui.snap_zero || sample.frames == 0 {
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

    /// Horizontal zoom on the Sample deck (`=`/`+`/`-`, `Ctrl+=`/`-`, `z=`/`z-`).
    pub(crate) fn zoom_sample_deck(&mut self, direction: i8) {
        let Some((inst, zone, module)) = self.focused_sample_target() else {
            return;
        };
        let frames = self
            .loaded_sample_for(inst, zone, module)
            .map_or(0, |s| s.frames);
        let prev =
            crate::state::sanitize_zoom(self.sample_ui.zoom, SAMPLE_ZOOM_MIN, SAMPLE_ZOOM_MAX);
        let next = if direction > 0 {
            (prev * 1.5).min(SAMPLE_ZOOM_MAX)
        } else {
            (prev / 1.5).max(SAMPLE_ZOOM_MIN)
        };
        self.sample_ui.zoom = if (next - 1.0).abs() < 0.05 { 1.0 } else { next };
        if frames > 0 {
            // Re-center viewport around cursor when zooming in/out.
            let vis = ((frames as f64) / f64::from(self.sample_ui.zoom))
                .round()
                .clamp(SAMPLE_MIN_VISIBLE_FRAMES.min(frames) as f64, frames as f64)
                as usize;
            let half = vis / 2;
            let ideal_start = self
                .sample_ui
                .cursor_frame
                .saturating_sub(half)
                .min(frames.saturating_sub(vis));
            let (vs, _) = sample_deck_window(
                self.sample_ui.cursor_frame,
                frames,
                self.sample_ui.zoom,
                ideal_start,
            );
            self.sample_ui.view_start_frame = vs;
        }
        self.status = format!("Sample zoom {:.1}×", self.sample_ui.zoom);
    }

    /// Reset Sample deck horizontal and vertical zoom to 1.0× (full file).
    pub(crate) fn zoom_sample_deck_reset(&mut self) {
        self.sample_ui.zoom = 1.0;
        self.sample_ui.v_zoom = 1.0;
        self.sample_ui.view_start_frame = 0;
        self.status = "Sample zoom 1.0× · full waveform".into();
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
        self.sample_ui.cursor_frame = if end { frames - 1 } else { 0 };
        let (vs, _) = sample_deck_window(
            self.sample_ui.cursor_frame,
            frames,
            self.sample_ui.zoom,
            self.sample_ui.view_start_frame,
        );
        self.sample_ui.view_start_frame = vs;
        self.update_sample_deck_status(inst, zone, module);
    }

    /// Page Sample deck cursor forward/backward by 50% of the visible window (`PgUp`/`PgDn`).
    pub(crate) fn navigate_sample_deck_page(&mut self, forward: bool, count: usize) {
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
        let (vs, ve) = sample_deck_window(
            self.sample_ui.cursor_frame,
            frames,
            self.sample_ui.zoom,
            self.sample_ui.view_start_frame,
        );
        let vis = ve.saturating_sub(vs).max(1);
        let stride = (vis / 2).max(1).saturating_mul(count.max(1));
        self.sample_ui.cursor_frame = if forward {
            self.sample_ui
                .cursor_frame
                .saturating_add(stride)
                .min(frames - 1)
        } else {
            self.sample_ui.cursor_frame.saturating_sub(stride)
        };
        let (nvs, _) =
            sample_deck_window(self.sample_ui.cursor_frame, frames, self.sample_ui.zoom, vs);
        self.sample_ui.view_start_frame = nvs;
        self.update_sample_deck_status(inst, zone, module);
    }

    /// Scrub the Sample deck cursor (`h`/`l` fine, `H`/`L` coarse) without mutating project state.
    pub(crate) fn scrub_sample_deck(&mut self, dir: isize, coarse: bool, count: usize) {
        let Some((inst, zone, module)) = self.focused_sample_target() else {
            return;
        };
        let frames = self
            .loaded_sample_for(inst, zone, module)
            .map_or(0, |s| s.frames);
        if frames == 0 {
            self.status = "No sample loaded · press B to browse samples".into();
            return;
        }
        let (vs, ve) = sample_deck_window(
            self.sample_ui.cursor_frame,
            frames,
            self.sample_ui.zoom,
            self.sample_ui.view_start_frame,
        );
        let vis = ve.saturating_sub(vs).max(1);
        let base = if coarse {
            (vis / 10).max(1)
        } else {
            (vis / 100).max(1)
        };
        let delta = base.saturating_mul(count.max(1));
        self.sample_ui.cursor_frame = if dir < 0 {
            self.sample_ui.cursor_frame.saturating_sub(delta)
        } else {
            self.sample_ui
                .cursor_frame
                .saturating_add(delta)
                .min(frames - 1)
        };
        let (nvs, _) =
            sample_deck_window(self.sample_ui.cursor_frame, frames, self.sample_ui.zoom, vs);
        self.sample_ui.view_start_frame = nvs;
        self.update_sample_deck_status(inst, zone, module);
    }

    pub(crate) fn step_sample_toolbar(&mut self, delta: isize) {
        if self.focused_sample_target().is_none() {
            return;
        }
        self.sample_ui.toolbar_field = self.sample_ui.toolbar_field.step(delta);
        self.status = format!(
            "Sample control: {} · e edit · Enter exact",
            self.sample_ui.toolbar_field.label()
        );
    }

    pub(crate) fn toggle_sample_zero_snap(&mut self) {
        if self.focused_sample_target().is_none() {
            return;
        }
        self.sample_ui.snap_zero = !self.sample_ui.snap_zero;
        self.status = if self.sample_ui.snap_zero {
            "Zero-crossing snap: ON".into()
        } else {
            "Zero-crossing snap: OFF (free sample-accurate placement)".into()
        };
    }

    pub(crate) fn sample_deck_browse_assign(&mut self) -> Result<Outcome> {
        let Some((inst, zone, module)) = self.focused_sample_target() else {
            return self.browse_samples();
        };
        self.begin_sample_browser(BrowserTarget::AssignModule {
            instrument: inst,
            zone_id: zone,
            module_id: Some(module),
        })
    }

    pub(crate) fn sample_deck_trim(&mut self) -> Option<Result<Outcome>> {
        let (inst, zone, module) = self.focused_sample_target()?;
        Some(self.apply(Action::ProcessSample {
            instrument: inst,
            zone,
            module,
            edit: SampleEditOp::Trim,
        }))
    }

    pub(crate) fn sample_deck_normalize(&mut self) -> Option<Result<Outcome>> {
        let (inst, zone, module) = self.focused_sample_target()?;
        Some(self.apply(Action::ProcessSample {
            instrument: inst,
            zone,
            module,
            edit: SampleEditOp::Normalize {
                target_dbfs: DEFAULT_NORMALIZE_TARGET_DBFS,
            },
        }))
    }

    pub(crate) fn sample_deck_write_riff(&mut self) -> Option<Result<Outcome>> {
        let (inst, zone, module) = self.focused_sample_target()?;
        Some(self.apply(Action::WriteSampleRiffMetadata {
            instrument: inst,
            zone,
            module,
        }))
    }

    pub(crate) fn jump_sample_marker(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
        forward: bool,
        count: usize,
    ) -> Outcome {
        let Some(smp) = self.sampler_module_at(inst, zone, module).cloned() else {
            return Outcome::default();
        };
        let Some(sample) = self.loaded_sample_for(inst, zone, module) else {
            return Outcome::default();
        };
        let frames = sample.frames;
        if frames == 0 {
            return Outcome::default();
        }
        let (start, end) = effective_sampler_bounds(&smp, frames);
        let mut markers: Vec<usize> = Vec::with_capacity(smp.slices.len() + 2);
        markers.push(start);
        for s in &smp.slices {
            if s.frame < frames {
                markers.push(s.frame);
            }
        }
        markers.push(end.saturating_sub(1));
        markers.sort_unstable();
        markers.dedup();
        if markers.is_empty() {
            return Outcome::default();
        }
        let mut cur = self.sample_ui.cursor_frame.min(frames - 1);
        for _ in 0..count.max(1) {
            if forward {
                if let Some(&next) = markers.iter().find(|&&m| m > cur) {
                    cur = next;
                } else {
                    break;
                }
            } else if let Some(&prev) = markers.iter().rev().find(|&&m| m < cur) {
                cur = prev;
            } else {
                break;
            }
        }
        self.sample_ui.cursor_frame = cur;
        let (vs, _) = sample_deck_window(
            cur,
            frames,
            self.sample_ui.zoom,
            self.sample_ui.view_start_frame,
        );
        self.sample_ui.view_start_frame = vs;
        self.update_sample_deck_status(inst, zone, module);
        Outcome::default()
    }

    pub(crate) fn set_sample_crop_from_cursor(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
        is_end: bool,
    ) -> Result<Outcome> {
        let sample = self
            .loaded_sample_for(inst, zone, module)
            .context("Load a sample first (press B)")?;
        ensure!(sample.frames > 16, "Sample is too short to crop");
        let cursor = self.sample_ui.cursor_frame.min(sample.frames - 1);
        let (start, end) = if is_end {
            (None, Some(cursor))
        } else {
            (Some(cursor), None)
        };
        self.set_sample_crop_bounds(inst, zone, module, start, end, true, true, None)
    }

    /// Single-point-of-truth crop-bound clamping (`min_span = 16`, optional zero-crossing snap,
    /// `0` full-length sentinel on `sample_end`, optional cursor follow, and optional Undo coalescing).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_sample_crop_bounds(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
        start: Option<usize>,
        end: Option<usize>,
        snap_zero: bool,
        update_cursor: bool,
        coalesce: Option<(CoalesceKey, bool)>,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        let sample = self.loaded_sample_for(inst, zone, module);
        let frames = sample.as_ref().map_or(0, |s| s.frames);
        let (cur_start, cur_end) = if frames > 0 {
            effective_sampler_bounds(&smp, frames)
        } else {
            (smp.sample_start, smp.sample_end)
        };
        let min_span = if frames > 16 { 16 } else { 1 };
        let new_start = start.map(|s| {
            if frames > 0 {
                let max_s = cur_end.saturating_sub(min_span);
                let clamped = s.min(max_s);
                if snap_zero {
                    sample
                        .as_ref()
                        .map_or(clamped, |buf| self.maybe_snap_frame(buf, clamped, 0, max_s))
                } else {
                    clamped
                }
            } else {
                s
            }
        });
        let eff_start = new_start.unwrap_or(cur_start);
        let mut cursor_next = new_start;
        let new_end = end.map(|e| {
            if frames > 0 {
                let min_e = eff_start.saturating_add(min_span).min(frames);
                let raw = e.clamp(min_e, frames);
                let snapped = if snap_zero {
                    sample
                        .as_ref()
                        .map_or(raw, |buf| self.maybe_snap_frame(buf, raw, min_e, frames))
                } else {
                    raw
                };
                cursor_next = Some(snapped.min(frames - 1));
                if snapped >= frames {
                    0
                } else {
                    snapped
                }
            } else {
                cursor_next = Some(e);
                e
            }
        });
        if update_cursor {
            if let Some(c) = cursor_next {
                self.sample_ui.cursor_frame = c;
            }
        }
        self.set_sampler_region_with_coalesce(
            inst, zone, module, new_start, new_end, None, None, None, None, coalesce,
        )
    }

    pub(crate) fn set_sample_loop_from_cursor(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
        is_end: bool,
    ) -> Result<Outcome> {
        let sample = self
            .loaded_sample_for(inst, zone, module)
            .context("Load a sample first (press B)")?;
        ensure!(sample.frames > 16, "Sample is too short to loop");
        let cursor = self.sample_ui.cursor_frame.min(sample.frames - 1);
        let (start, end) = if is_end {
            (None, Some(cursor))
        } else {
            (Some(cursor), None)
        };
        self.set_sample_loop_bounds(inst, zone, module, start, end, true, true, None)
    }

    /// Single-point-of-truth loop-bound clamping (`min_span = 16` inside active crop bounds,
    /// optional zero-crossing snap, automatic `SampleLoopMode::Off -> Forward` activation,
    /// optional cursor follow, and optional Undo coalescing).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_sample_loop_bounds(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
        start: Option<usize>,
        end: Option<usize>,
        snap_zero: bool,
        update_cursor: bool,
        coalesce: Option<(CoalesceKey, bool)>,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        let sample = self.loaded_sample_for(inst, zone, module);
        let frames = sample.as_ref().map_or(0, |s| s.frames);
        let (start_b, end_b) = if frames > 0 {
            effective_sampler_bounds(&smp, frames)
        } else {
            (smp.sample_start, smp.sample_end)
        };
        let min_span = if frames > 16 { 16 } else { 1 };
        let cur_ls = if frames > 0 {
            smp.loop_start
                .clamp(start_b, end_b.saturating_sub(min_span))
        } else {
            smp.loop_start
        };
        let cur_le = if frames > 0 {
            if smp.loop_end == 0 {
                end_b
            } else {
                smp.loop_end
                    .clamp(cur_ls.saturating_add(min_span).min(end_b), end_b)
            }
        } else {
            smp.loop_end
        };
        let new_ls = start.map(|s| {
            if frames > 0 {
                let max_ls = cur_le.saturating_sub(min_span).max(start_b);
                let clamped = s.clamp(start_b, max_ls);
                if snap_zero {
                    sample.as_ref().map_or(clamped, |buf| {
                        self.maybe_snap_frame(buf, clamped, start_b, max_ls)
                    })
                } else {
                    clamped
                }
            } else {
                s
            }
        });
        let eff_ls = new_ls.unwrap_or(cur_ls);
        let mut cursor_next = new_ls;
        let new_le = end.map(|e| {
            if frames > 0 {
                let min_le = eff_ls.saturating_add(min_span).min(end_b);
                let clamped = e.clamp(min_le, end_b);
                let snapped = if snap_zero {
                    sample.as_ref().map_or(clamped, |buf| {
                        self.maybe_snap_frame(buf, clamped, min_le, end_b)
                    })
                } else {
                    clamped
                };
                cursor_next = Some(snapped.min(frames - 1));
                snapped
            } else {
                cursor_next = Some(e);
                e
            }
        });
        if update_cursor {
            if let Some(c) = cursor_next {
                self.sample_ui.cursor_frame = c;
            }
        }
        let enable_mode = (smp.loop_mode == SampleLoopMode::Off).then_some(SampleLoopMode::Forward);
        self.set_sampler_region_with_coalesce(
            inst,
            zone,
            module,
            None,
            None,
            enable_mode,
            new_ls,
            new_le.or_else(|| (new_ls.is_some() && frames > 0).then_some(cur_le)),
            None,
            coalesce,
        )
    }

    pub(crate) fn cycle_sample_loop_mode(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        let next = match smp.loop_mode {
            SampleLoopMode::Off => SampleLoopMode::Forward,
            SampleLoopMode::Forward => SampleLoopMode::PingPong,
            SampleLoopMode::PingPong => SampleLoopMode::Off,
        };
        self.apply(Action::SetSamplerRegion {
            instrument: inst,
            zone,
            module,
            sample_start: None,
            sample_end: None,
            loop_mode: Some(next),
            loop_start: None,
            loop_end: None,
            loop_xfade_ms: None,
        })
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
            .context("Load a sample first (press B)")?;
        let frames = sample.frames;
        ensure!(frames > 16, "Sample is too short to slice");
        let (start, end) = effective_sampler_bounds(&smp, frames);
        let snapped = self.maybe_snap_frame(
            &sample,
            self.sample_ui.cursor_frame,
            start,
            end.saturating_sub(1),
        );
        let mut slices = smp.slices.clone();
        if slices.is_empty() && snapped > start.saturating_add(64) {
            slices.push(SampleSlice::new(start, None));
        }
        if slices.iter().any(|s| s.frame.abs_diff(snapped) <= 8) {
            self.status = "A slice marker already sits at the cursor".into();
            return Ok(Outcome::default());
        }
        ensure!(
            slices.len() < MAX_SAMPLE_SLICES,
            "Maximum of {MAX_SAMPLE_SLICES} slice markers reached"
        );
        slices.push(SampleSlice::new(snapped, None));
        self.sample_ui.cursor_frame = snapped;
        self.apply(Action::SetSamplerSlices {
            instrument: inst,
            zone,
            module,
            slices,
        })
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
            self.status = "No slice markers to delete".into();
            return Ok(Outcome::default());
        }
        let cursor = self.sample_ui.cursor_frame;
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
        let out = self.apply(Action::SetSamplerSlices {
            instrument: inst,
            zone,
            module,
            slices,
        })?;
        self.status = format!(
            "Deleted slice {} (frame {}) · {} remaining",
            idx + 1,
            removed.frame,
            self.sampler_module_at(inst, zone, module)
                .map_or(0, |s| s.slices.len())
        );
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
            self.status = "No slice markers to clear".into();
            return Ok(Outcome::default());
        }
        self.apply(Action::SetSamplerSlices {
            instrument: inst,
            zone,
            module,
            slices: Vec::new(),
        })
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
            .context("Load a sample first (press B)")?;
        let (start, end) = effective_sampler_bounds(&smp, sample.frames);
        let frames = detect_transient_slices(
            &sample.left,
            sample.right.as_deref(),
            sample.sample_rate,
            start,
            end,
            self.sample_ui.sensitivity,
            self.sample_ui.min_gap_ms,
            MAX_SAMPLE_SLICES,
        );
        let slices: Vec<SampleSlice> = frames
            .into_iter()
            .map(|f| SampleSlice::new(f, None))
            .collect();
        let count = slices.len();
        let out = self.apply(Action::SetSamplerSlices {
            instrument: inst,
            zone,
            module,
            slices,
        })?;
        self.status = format!(
            "Auto-sliced {count} transient{} (sens {:.0}%, gap {:.0}ms) · K converts to Rack Kit",
            if count == 1 { "" } else { "s" },
            self.sample_ui.sensitivity * 100.0,
            self.sample_ui.min_gap_ms
        );
        Ok(out)
    }

    pub(crate) fn auto_slice_grid(&mut self, inst: Id, zone: u16, module: u16) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        let sample = self
            .loaded_sample_for(inst, zone, module)
            .context("Load a sample first (press B)")?;
        let (start, end) = effective_sampler_bounds(&smp, sample.frames);
        let divs = self.sample_ui.grid_divisions.clamp(2, 32);
        let frames = detect_grid_slices(
            start,
            end,
            divs,
            &sample.left,
            sample.right.as_deref(),
            sample.sample_rate,
            self.sample_ui.snap_zero,
        );
        let slices: Vec<SampleSlice> = frames
            .into_iter()
            .map(|f| SampleSlice::new(f, None))
            .collect();
        let count = slices.len();
        let out = self.apply(Action::SetSamplerSlices {
            instrument: inst,
            zone,
            module,
            slices,
        })?;
        self.status = format!(
            "Grid-sliced into {count} equal region{} · K converts to Rack Kit",
            if count == 1 { "" } else { "s" }
        );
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
            "No slice markers to rename · press e then s, d, or D first"
        );
        let frames = self
            .loaded_sample_for(inst, zone, module)
            .map_or(usize::MAX, |s| s.frames);
        let (start, end) = effective_sampler_bounds(&smp, frames);
        let regions = slice_regions(&smp.slices, start, end);
        let active_region =
            active_slice_index_for_cursor(&regions, self.sample_ui.cursor_frame).unwrap_or(0);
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
            .context("Load a sample first (press B)")?;
        let (start, end) = effective_sampler_bounds(&smp, sample.frames);
        let regions = slice_regions(&smp.slices, start, end);
        let (a_start, a_end, label) = if let Some(idx) =
            active_slice_index_for_cursor(&regions, self.sample_ui.cursor_frame)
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
            instrument_id: inst,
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
                instrument: inst,
                zone_id: zone,
                module_id: Some(module),
            });
        }
        match self.sample_ui.toolbar_field {
            SampleToolbarField::SnapZero => {
                self.sample_ui.snap_zero = !self.sample_ui.snap_zero;
                self.status = format!(
                    "Zero-crossing snap: {}",
                    if self.sample_ui.snap_zero {
                        "ON"
                    } else {
                        "OFF"
                    }
                );
                Ok(Outcome::default())
            }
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
                let addr = ParamAddress::Module {
                    instrument: inst,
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

    /// Scalar adjustment (`h`/`l` fine, `H`/`L` coarse in `Mode::Edit`) on the Sample deck.
    pub(crate) fn nudge_sample_deck(
        &mut self,
        dir: i8,
        coarse: bool,
        repeat: bool,
    ) -> Result<Outcome> {
        let Some((inst, zone, module)) = self.focused_sample_target() else {
            return Ok(Outcome::default());
        };
        let sign = if dir < 0 { -1.0f32 } else { 1.0f32 };
        match self.sample_ui.toolbar_field {
            SampleToolbarField::Sensitivity => {
                let step = if coarse { 0.15 } else { 0.05 };
                self.sample_ui.sensitivity =
                    (self.sample_ui.sensitivity + sign * step).clamp(0.05, 1.0);
                self.status = format!(
                    "Transient sensitivity: {:.0}% · press d to re-slice",
                    self.sample_ui.sensitivity * 100.0
                );
                Ok(Outcome::default())
            }
            SampleToolbarField::MinGap => {
                let step = if coarse { 50.0 } else { 10.0 };
                self.sample_ui.min_gap_ms =
                    (self.sample_ui.min_gap_ms + sign * step).clamp(10.0, 500.0);
                self.status = format!(
                    "Transient min gap: {:.0}ms · press d to re-slice",
                    self.sample_ui.min_gap_ms
                );
                Ok(Outcome::default())
            }
            SampleToolbarField::GridDivisions => {
                let step: isize = if coarse { 4 } else { 1 };
                let delta = if dir < 0 { -step } else { step };
                self.sample_ui.grid_divisions =
                    (self.sample_ui.grid_divisions as isize + delta).clamp(2, 32) as usize;
                self.status = format!(
                    "Grid divisions: {} · press D to grid-slice",
                    self.sample_ui.grid_divisions
                );
                Ok(Outcome::default())
            }
            SampleToolbarField::SnapZero => {
                if !repeat {
                    self.sample_ui.snap_zero = !self.sample_ui.snap_zero;
                    self.status = format!(
                        "Zero-crossing snap: {}",
                        if self.sample_ui.snap_zero {
                            "ON"
                        } else {
                            "OFF"
                        }
                    );
                }
                Ok(Outcome::default())
            }
            SampleToolbarField::LoopXfade => {
                let smp = self
                    .sampler_module_at(inst, zone, module)
                    .context("Sampler module missing")?
                    .clone();
                let step = if coarse { 5.0 } else { 1.0 };
                let next = (smp.loop_xfade_ms + sign * step).clamp(0.0, 50.0);
                self.commit_sampler_edit(
                    inst,
                    zone,
                    module,
                    |s| s.loop_xfade_ms = next,
                    format!("Loop crossfade → {next:.1}ms"),
                    Some((
                        CoalesceKey::SampleLoopXfade {
                            instrument: inst,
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
            self.status = "No sample loaded · press B to browse samples".into();
            return Ok(Outcome::default());
        };
        if smp.slices.is_empty() {
            self.status =
                "No slice marker to nudge · press s, d, or D in e Edit to add slices".into();
            return Ok(Outcome::default());
        }
        let frames = sample.frames;
        let (vs, ve) = sample_deck_window(
            self.sample_ui.cursor_frame,
            frames,
            self.sample_ui.zoom,
            self.sample_ui.view_start_frame,
        );
        let vis = ve.saturating_sub(vs).max(1);
        let step = if coarse {
            (vis / 25).max(16)
        } else {
            (vis / 200).max(1)
        };
        let cursor = self.sample_ui.cursor_frame;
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
            self.sample_ui.snap_zero && !repeat,
            true,
            Some((
                CoalesceKey::SampleSliceMove {
                    instrument: inst,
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
            smp.slices[index - 1].frame.saturating_add(16)
        };
        let max_f = if index + 1 < smp.slices.len() {
            smp.slices[index + 1].frame.saturating_sub(16)
        } else if frames > 0 {
            end.saturating_sub(16)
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
        self.sample_ui.cursor_frame = next_frame;
        if frames > 0 {
            let (nvs, _) = sample_deck_window(
                next_frame,
                frames,
                self.sample_ui.zoom,
                self.sample_ui.view_start_frame,
            );
            self.sample_ui.view_start_frame = nvs;
        }
        let time_str = format_sample_time(next_frame, sr);
        let frames_opt = (frames > 0).then_some(frames);
        self.commit_sampler_edit(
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
        )
    }

    /// Universal reset (`Backspace` in `Mode::Edit`) on the Sample deck.
    pub(crate) fn reset_sample_deck_focused(&mut self) -> Result<Outcome> {
        let Some((inst, zone, module)) = self.focused_sample_target() else {
            return Ok(Outcome::default());
        };
        match self.sample_ui.toolbar_field {
            SampleToolbarField::Sensitivity => {
                self.sample_ui.sensitivity = 0.55;
                self.status = "Transient sensitivity reset → 55%".into();
                Ok(Outcome::default())
            }
            SampleToolbarField::MinGap => {
                self.sample_ui.min_gap_ms = 50.0;
                self.status = "Transient min gap reset → 50ms".into();
                Ok(Outcome::default())
            }
            SampleToolbarField::GridDivisions => {
                self.sample_ui.grid_divisions = 8;
                self.status = "Grid divisions reset → 8".into();
                Ok(Outcome::default())
            }
            SampleToolbarField::SnapZero => {
                self.sample_ui.snap_zero = true;
                self.status = "Zero-crossing snap reset → ON".into();
                Ok(Outcome::default())
            }
            SampleToolbarField::LoopXfade => self.apply(Action::SetSamplerRegion {
                instrument: inst,
                zone,
                module,
                sample_start: None,
                sample_end: None,
                loop_mode: None,
                loop_start: None,
                loop_end: None,
                loop_xfade_ms: Some(4.0),
            }),
            SampleToolbarField::Cursor => self.apply(Action::SetSamplerRegion {
                instrument: inst,
                zone,
                module,
                sample_start: Some(0),
                sample_end: Some(0),
                loop_mode: Some(SampleLoopMode::Off),
                loop_start: Some(0),
                loop_end: Some(0),
                loop_xfade_ms: None,
            }),
        }
    }

    /// Helper mutating a single `SamplerModule` inside an instrument's `RackPatch`
    /// through the validated `Document::commit` pipeline.
    pub(crate) fn commit_sampler_edit(
        &mut self,
        instrument: Id,
        zone: u16,
        module: u16,
        mutate: impl FnOnce(&mut SamplerModule),
        label: String,
        coalesce: Option<(CoalesceKey, bool)>,
    ) -> Result<Outcome> {
        let mut rack = self
            .instrument(instrument)
            .context("Instrument missing")?
            .rack
            .clone();
        let z = rack.zone_mut(zone).context("Rack zone missing")?;
        let m = z.module_mut(module).context("Rack module missing")?;
        match &mut m.kind {
            ModuleKind::Sampler(smp) => mutate(smp),
            _ => bail!("Module {} is not a Sampler", m.name),
        }
        let edits = vec![Edit::UpdateRackPatch {
            id: instrument,
            rack,
        }];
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
    pub(crate) fn set_sampler_region_with_coalesce(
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
        let frames = self
            .loaded_sample_for(instrument, zone, module)
            .map_or(0, |s| s.frames);
        let sr = self
            .loaded_sample_for(instrument, zone, module)
            .map_or(0, |s| s.sample_rate);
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
                        e.clamp(smp.sample_start.saturating_add(1), frames)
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
                        le.clamp(smp.loop_start.saturating_add(1), frames)
                    } else {
                        le
                    };
                }
                if smp.loop_end > 0 && smp.loop_start >= smp.loop_end {
                    smp.loop_start = smp.loop_end.saturating_sub(1);
                }
                if let Some(xf) = loop_xfade_ms {
                    smp.loop_xfade_ms = xf.clamp(0.0, 50.0);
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
        instrument: Id,
        zone: u16,
        module: u16,
        replace_existing: bool,
        create_node: bool,
        choke_group: Option<u8>,
        kit_name: Option<String>,
    ) -> Result<Outcome> {
        let source_inst = self
            .instrument(instrument)
            .context("Source instrument missing")?
            .clone();
        let source_smp = self
            .sampler_module_at(instrument, zone, module)
            .context("Source Sampler module missing")?
            .clone();
        let sample = self
            .loaded_sample_for(instrument, zone, module)
            .context("Load a sample before slicing to a Rack kit")?;
        ensure!(
            !source_smp.slices.is_empty(),
            "No slice markers yet · press e then d (auto), D (grid), or s (split) first"
        );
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
                    source_inst.name.clone()
                }
            });
        let kit_rack = RackPatch::from_sample_slices(
            &base_label,
            &source_smp,
            frames,
            choke_group.or(Some(1)),
        )?;

        let mut edits = Vec::new();
        let project = self.doc.project();
        let mut id_count = 0usize;
        if !replace_existing {
            id_count += 2; // channel + instrument
        }
        if create_node {
            id_count += 3; // node + lane + placement
        }
        let ids = self.doc.fresh_ids(id_count)?;
        let mut id_cursor = 0usize;

        let (target_inst_id, inst_display_name) = if replace_existing {
            edits.push(Edit::UpdateRackPatch {
                id: instrument,
                rack: kit_rack,
            });
            (instrument, source_inst.name.clone())
        } else {
            let ch_id = ids[id_cursor];
            let inst_id = ids[id_cursor + 1];
            id_cursor += 2;
            let raw_name = if base_label.to_ascii_lowercase().ends_with("kit") {
                base_label.clone()
            } else {
                format!("{base_label} Kit")
            };
            let inst_name = crate::unique_name(
                &raw_name,
                project.instruments.iter().map(|i| i.name.as_str()),
                None,
            );
            let ch_name = crate::unique_name(
                &inst_name,
                project.mixer.channels.iter().map(|c| c.name.as_str()),
                None,
            );
            edits.push(Edit::CreateChannel {
                channel: Channel::new(ch_id, ChannelKind::Audio, ch_name),
            });
            edits.push(Edit::CreateInstrument {
                instrument: InstrumentInstance {
                    id: inst_id,
                    name: inst_name.clone(),
                    rack: kit_rack,
                    channel: ch_id,
                },
            });
            (inst_id, inst_name)
        };

        let mut created_node: Option<(Id, Id, Id, usize)> = None;
        if create_node {
            let node_id = ids[id_cursor];
            let lane_id = ids[id_cursor + 1];
            let placement_id = ids[id_cursor + 2];

            // Build a musically timed sequential chromatic slice node (C2 = MIDI 36 + i).
            let crop_span = crop_end.saturating_sub(crop_start).max(1);
            let step_secs = 60.0 / project.bpm.max(20.0) / 4.0;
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
                ev.velocity = 0.9;
                ev.gate = gate;
                events.push(ev);
            }

            let node_name = crate::unique_name(
                &format!("{inst_display_name} Slices"),
                project.nodes.iter().filter_map(|n| n.name_str()),
                None,
            );
            let lane_name = crate::unique_name(
                &inst_display_name,
                project.lanes.iter().map(|l| l.name.as_str()),
                None,
            );
            let bar_map = project.bar_map();
            let start_step = bar_map.snap_bar_down(u64::from(self.arrange_ui.step)) as u32;
            let bar_spb = bar_map.bar_at_step(u64::from(start_step)).length_steps;
            let length_steps = (pat_len as u32).max(bar_spb).div_ceil(bar_spb) * bar_spb;
            let needed_bars = bar_map.bars_covering(u64::from(start_step + length_steps));
            if needed_bars > project.bars && needed_bars <= material::MAX_BARS {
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
                    instrument: target_inst_id,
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
                "Sliced {pad_count} regions → '{inst_display_name}' ({pad_count} zones + {pat_len}-step node){truncation}"
            ),
            None => format!("Sliced {pad_count} regions → '{inst_display_name}' ({pad_count} zones){truncation}"),
        };

        let mut out = self.commit(edits, label)?;
        self.sync_loaded_samples();
        out.samples_changed = true;
        if let Some((node_id, lane_id, placement_id, _)) = created_node {
            self.selected_node = Some(node_id);
            self.selected_lane = Some(lane_id);
            self.selected_placement = Some(placement_id);
        }
        self.selected_instrument = Some(target_inst_id);
        self.rack_ui.zone_cursor = 0;
        self.rack_ui.panel_slot = 0;
        self.rack_ui.tab = RackTab::Zones;
        self.open_instrument(target_inst_id)?;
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
        self.assets.library.invalidate_decoded_cache();
        self.sync_loaded_samples();
        let fname = resolved
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(locator);
        self.status = format!(
            "Wrote RIFF metadata to '{fname}' ({} slice{} · loop {})",
            meta.slices.len(),
            if meta.slices.len() == 1 { "" } else { "s" },
            meta.loop_mode.label()
        );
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
            .context("Load a sample first (press B)")?;
        let total_frames = sample.frames;
        ensure!(total_frames > 0, "Sample has zero audio frames");
        let (crop_start, crop_end) = effective_sampler_bounds(&smp, total_frames);
        let sr = sample.sample_rate.max(8_000);

        let mut updated_smp = smp.clone();
        let (new_left, new_right, suffix, summary_detail, reset_viewport) = match op {
            SampleEditOp::Trim => {
                ensure!(
                    crop_start > 0 || crop_end < total_frames,
                    "Set crop bounds in e Edit ([ and ]) before trimming to a new WAV"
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
                    if ov_end > ov_start.saturating_add(16) {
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
                    self.sample_ui.cursor_frame,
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
                    self.sample_ui.cursor_frame,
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
            self.unique_sample_paths("samples", &format!("{source_stem}-{suffix}"), suffix);
        self.io
            .write_atomic(&abs_path, MAX_SAMPLE_FILE_BYTES, &wav_bytes)
            .with_context(|| format!("Writing processed WAV '{}'", abs_path.display()))?;

        self.assets
            .library
            .set_project_dir_if_unset(self.doc.asset_base());
        self.assets.library.register_file(&abs_path);
        let decoded = self
            .load_library_sample(&rel_path)
            .with_context(|| format!("Loading processed WAV '{rel_path}'"))?;

        updated_smp.path = Some(rel_path.clone());
        let label = format!("{summary_detail} → {rel_path}");
        let mut out = self.commit_sampler_edit(
            instrument,
            zone,
            module,
            |s| *s = updated_smp,
            label.clone(),
            None,
        )?;
        self.assets
            .samples
            .insert(module_sample_key(instrument, zone, module), decoded);
        if reset_viewport {
            self.sample_ui.cursor_frame = 0;
            self.sample_ui.zoom = 1.0;
            self.sample_ui.view_start_frame = 0;
        } else {
            self.sample_ui.cursor_frame = self
                .sample_ui
                .cursor_frame
                .min(new_frames.saturating_sub(1));
        }
        self.status = format!("{label} (u undoes)");
        out.samples_changed = true;
        Ok(out)
    }
}
