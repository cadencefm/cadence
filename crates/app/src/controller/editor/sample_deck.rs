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
use cadence_core::rack::ModuleSampleKey;
use cadence_core::rack::{
    module_sample_key, ModuleParam, SampleLoopMode, SamplerModule, MAX_ZONES,
};
use cadence_core::sampler::{
    encode_wav_with_metadata_bytes, normalize_slices, update_wav_riff_metadata_bytes,
    SampleMetadata, SamplePreview, SampleSlice, MAX_SAMPLE_FILE_BYTES, MAX_SAMPLE_SLICES,
};

/// The same sampler operation can originate from a focused lens or a named module.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SampleCommand {
    Audition,
    DetectHits,
    Grid,
    RenameSlice(usize),
    ClearSlices,
    Process(SampleEditOp),
    BuildKit,
    WriteMetadata,
}

impl SampleCommand {
    pub(crate) fn on_selection(self, app: &mut App) -> Result<Outcome> {
        let (rack, zone, module) = app
            .resolve_sample_deck_target()
            .context("No Sampler Rack in project")?;
        if matches!(self, Self::DetectHits | Self::Grid | Self::Process(_)) {
            app.open_sample_deck_for(rack, zone, module)?;
        }
        self.on_module(app, module_sample_key(rack, zone, module))
    }

    pub(crate) fn on_module(self, app: &mut App, target: ModuleSampleKey) -> Result<Outcome> {
        let ModuleSampleKey {
            rack_id: rack,
            zone_id: zone,
            module_id: module,
        } = target;
        match self {
            Self::Audition => app.audition_active_sample_slice(rack, zone, module),
            Self::DetectHits => app.auto_slice_transients(rack, zone, module),
            Self::Grid => app.auto_slice_grid(rack, zone, module),
            Self::RenameSlice(index) => app.begin_rename_sample_slice(rack, zone, module, index),
            Self::ClearSlices => app.clear_sample_slices(rack, zone, module),
            Self::Process(edit) => app.apply_process_sample(rack, zone, module, edit),
            Self::BuildKit => app.open_slice_to_kit_picker(rack, zone, module),
            Self::WriteMetadata => app.apply_write_sample_riff_metadata(rack, zone, module),
        }
    }
}

const MIN_REGION_FRAMES: usize = 16;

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
        let (crop_start, crop_end) = module.crop_bounds(frames);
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

/// The first visible marker also owns the lead-in before its start.
pub(crate) fn active_slice_at_cursor<'a>(
    markers: impl Iterator<Item = cadence_core::dsp::SliceMarker<'a>>,
    cursor: usize,
) -> Option<(usize, cadence_core::dsp::SliceMarker<'a>)> {
    let mut numbered = markers.enumerate();
    let first = numbered.next()?;
    Some(
        numbered
            .take_while(|(_, marker)| marker.start_frame <= cursor)
            .last()
            .unwrap_or(first),
    )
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
        if let Some(key) = self.shortcut_hint(crate::commands::StudioCommand::BrowseSamples) {
            message.push_str(&format!(" · {key} opens the browser"));
        }
        message
    }

    pub(crate) fn sampler_target_for_rack(&self, rack_id: Id) -> Option<(Id, u16, u16)> {
        self.editor
            .workspace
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
        match self.lenses().lens_at(DeckKind::Sample, tile)?.target {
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
        for r in self.project().voice_racks() {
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
        self.set_status(if !self.recording().is_active() {
            self.sample_required()
        } else {
            "Sample deck · live recording monitor".into()
        });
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
        self.editor.workspace.select_zone(
            self.playback.project(),
            rack,
            crate::workspace::ZoneChoice::Id(zone),
            None,
        );
        self.sync_view();
        self.editor.workspace.open_sample(target, frames, start);
        self.update_sample_deck_status(rack, zone, module);
        Ok(Outcome::default())
    }

    pub(crate) fn update_sample_deck_status(&mut self, instrument: Id, zone: u16, module: u16) {
        let Some(smp) = self.sampler_module_at(instrument, zone, module) else {
            return;
        };
        let Some(sample) = self.loaded_sample_for(instrument, zone, module) else {
            self.set_status(self.sample_required());
            return;
        };
        let frames = sample.frames;
        let cursor = self
            .sample_ui()
            .cursor_frame()
            .min(frames.saturating_sub(1));
        let markers = smp.visible_markers(frames);
        let time_str = format_sample_time(cursor, sample.sample_rate);
        let slice_hint = active_slice_at_cursor(markers.clone(), cursor)
            .map(|(idx, marker)| {
                let label = marker.label.map(|s| format!(" '{s}'")).unwrap_or_default();
                format!(" · Slice {}/{}{}", idx + 1, markers.count(), label)
            })
            .unwrap_or_default();
        let snap = if self.sample_ui().snap_zero() {
            "ZC"
        } else {
            "FREE"
        };
        self.set_status(format!(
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
        if !self.sample_ui().snap_zero() || sample.frames == 0 {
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
        self.editor
            .workspace
            .seek_sample(if end { frames - 1 } else { 0 }, frames);
        self.update_sample_deck_status(inst, zone, module);
    }

    pub(crate) fn seek_sample_frame(&mut self, (rack, zone, module): (Id, u16, u16), frame: usize) {
        let sample = self.loaded_sample_for(rack, zone, module);
        self.editor
            .workspace
            .seek_sample(frame, sample.as_ref().map_or(0, |s| s.frames));
        if sample.is_some() {
            self.update_sample_deck_status(rack, zone, module);
        }
    }

    pub(crate) fn seek_sample_slice(&mut self, (rack, zone, module): (Id, u16, u16), index: usize) {
        if let Some(slice) = self
            .sampler_module_at(rack, zone, module)
            .and_then(|s| s.slices.get(index))
        {
            self.seek_sample_frame((rack, zone, module), slice.frame);
        }
    }

    pub(super) fn set_sample_setting(&mut self, value: crate::workspace::SampleSetting) {
        let message = self.editor.workspace.apply_sample_setting(value);
        self.set_status(message);
    }

    pub(crate) fn toggle_sample_snap(&mut self) -> Outcome {
        self.set_sample_setting(crate::workspace::SampleSetting::SnapZero(
            !self.sample_ui().snap_zero(),
        ));
        Outcome::default()
    }

    pub(crate) fn sample_deck_browse_assign(
        &mut self,
        (rack, zone, module): (Id, u16, u16),
    ) -> Result<Outcome> {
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
                if !self.input().drag().is_active() && lo < hi {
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
        let (start, end) = smp.crop_bounds(frames);
        let snapped = self.maybe_snap_frame(
            &sample,
            self.sample_ui().cursor_frame(),
            start,
            end.saturating_sub(1),
        );
        let mut slices = smp.slices.clone();
        if slices.is_empty() && snapped > start.saturating_add(64) {
            slices.push(SampleSlice::new(start, None));
        }
        if slices.iter().any(|s| s.frame.abs_diff(snapped) <= 8) {
            self.set_status("A slice marker already sits at the cursor");
            return Ok(Outcome::default());
        }
        ensure!(
            slices.len() < MAX_SAMPLE_SLICES,
            "Maximum of {MAX_SAMPLE_SLICES} slice markers reached"
        );
        slices.push(SampleSlice::new(snapped, None));
        let out = self.apply_set_sampler_slices(inst, zone, module, slices)?;
        self.editor.workspace.seek_sample(snapped, frames);
        Ok(out)
    }

    pub(crate) fn delete_sample_slice_at_cursor(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let Some(idx) = self.active_sample_marker(inst, zone, module) else {
            self.set_status("No slice markers in the crop to delete");
            return Ok(Outcome::default());
        };
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?;
        let mut slices = smp.slices.clone();
        let removed = slices.remove(idx);
        let out = self.apply_set_sampler_slices(inst, zone, module, slices)?;
        self.set_status(format!(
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
            self.set_status("No slice markers to clear");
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
        let (start, end) = smp.crop_bounds(sample.frames);
        let frames = detect_transient_slices(
            &sample.left,
            sample.right.as_deref(),
            sample.sample_rate,
            start,
            end,
            self.sample_ui().sensitivity(),
            self.sample_ui().min_gap_ms(),
            MAX_SAMPLE_SLICES,
        );
        let slices: Vec<SampleSlice> = frames
            .into_iter()
            .map(|f| SampleSlice::new(f, None))
            .collect();
        let count = slices.len();
        let out = self.apply_set_sampler_slices(inst, zone, module, slices)?;
        self.set_status(format!(
            "Auto-sliced {count} transient{} (sens {:.0}%, gap {:.0}ms) · ready to convert to a Rack Kit",
            if count == 1 { "" } else { "s" },
            self.sample_ui().sensitivity() * 100.0,
            self.sample_ui().min_gap_ms()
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
        let (start, end) = smp.crop_bounds(sample.frames);
        let divs = self.sample_ui().grid_divisions();
        let frames = detect_grid_slices(
            start,
            end,
            divs,
            &sample.left,
            sample.right.as_deref(),
            sample.sample_rate,
            self.sample_ui().snap_zero(),
        );
        let slices: Vec<SampleSlice> = frames
            .into_iter()
            .map(|f| SampleSlice::new(f, None))
            .collect();
        let count = slices.len();
        let out = self.apply_set_sampler_slices(inst, zone, module, slices)?;
        self.set_status(format!(
            "Grid-sliced into {count} equal region{} · ready to convert to a Rack Kit",
            if count == 1 { "" } else { "s" }
        ));
        Ok(out)
    }

    pub(crate) fn active_sample_marker(&self, rack: Id, zone: u16, module: u16) -> Option<usize> {
        let smp = self.sampler_module_at(rack, zone, module)?;
        let frames = self.module_sample_frames(rack, zone, module);
        let (_, marker) =
            active_slice_at_cursor(smp.visible_markers(frames), self.sample_ui().cursor_frame())?;
        Some(marker.index)
    }

    pub(crate) fn begin_rename_active_slice(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let index = self
            .active_sample_marker(inst, zone, module)
            .context("Add a slice marker to the crop before renaming it")?;
        self.begin_rename_sample_slice(inst, zone, module, index)
    }

    pub(crate) fn audition_active_sample_slice(
        &mut self,
        inst: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?;
        let sample = self
            .loaded_sample_for(inst, zone, module)
            .with_context(|| self.sample_required())?;
        let (a_start, a_end, label) = if let Some((idx, marker)) = active_slice_at_cursor(
            smp.visible_markers(sample.frames),
            self.sample_ui().cursor_frame(),
        ) {
            let name = marker
                .label
                .map(str::to_string)
                .unwrap_or_else(|| format!("Slice {}", idx + 1));
            (marker.start_frame, marker.end_frame, name)
        } else {
            let (start, end) = smp.crop_bounds(sample.frames);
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
            return self.sample_deck_browse_assign((inst, zone, module));
        }
        match self.sample_ui().toolbar_field() {
            SampleToolbarField::SnapZero => Ok(self.toggle_sample_snap()),
            SampleToolbarField::Cursor => match self.active_sample_marker(inst, zone, module) {
                Some(index) => self.begin_rename_sample_slice(inst, zone, module, index),
                None => self.audition_active_sample_slice(inst, zone, module),
            },
            field @ (SampleToolbarField::LoopXfade
            | SampleToolbarField::Sensitivity
            | SampleToolbarField::MinGap
            | SampleToolbarField::GridDivisions) => self.begin_sample_toolbar_value_input(field),
        }
    }

    /// Scalar adjustment (fine or coarse, with undo coalescing) on the Sample deck.
    pub(crate) fn nudge_sample_deck(
        &mut self,
        (inst, zone, module): (Id, u16, u16),
        dir: i8,
        coarse: bool,
        repeat: bool,
    ) -> Result<Outcome> {
        match self.sample_ui().toolbar_field() {
            SampleToolbarField::SnapZero if repeat => Ok(Outcome::default()),
            SampleToolbarField::Sensitivity
            | SampleToolbarField::MinGap
            | SampleToolbarField::GridDivisions
            | SampleToolbarField::SnapZero => {
                if let Some(value) = self.sample_ui().nudged_setting(dir, coarse) {
                    self.set_sample_setting(value);
                }
                Ok(Outcome::default())
            }
            SampleToolbarField::LoopXfade => {
                let smp = self
                    .sampler_module_at(inst, zone, module)
                    .context("Sampler module missing")?;
                let next = ModuleParam::LoopXfade.nudge_native(smp.loop_xfade_ms, dir, coarse);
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
        let Some(sample) = self.loaded_sample_for(inst, zone, module) else {
            self.set_status(self.sample_required());
            return Ok(Outcome::default());
        };
        let Some(idx) = self.active_sample_marker(inst, zone, module) else {
            self.set_status("Add a slice marker to the crop before moving it");
            return Ok(Outcome::default());
        };
        let frames = sample.frames;
        let (vs, ve) = self.sample_ui().window(frames);
        let vis = ve.saturating_sub(vs).max(1);
        let step = if coarse {
            (vis / 25).max(MIN_REGION_FRAMES)
        } else {
            (vis / 200).max(1)
        };
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?;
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
            self.sample_ui().snap_zero() && !repeat,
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
            .context("Sampler module missing")?;
        let Some(marker) = smp.slices.get(index) else {
            return Ok(Outcome::default());
        };
        let sample = self.loaded_sample_for(inst, zone, module);
        let frames = sample.as_ref().map_or(0, |s| s.frames);
        let sr = sample.as_ref().map_or(0, |s| s.sample_rate);
        let (start, end) = if frames > 0 {
            smp.crop_bounds(frames)
        } else {
            (smp.sample_start, usize::MAX)
        };
        if !(start..end).contains(&marker.frame) {
            return Ok(Outcome::default());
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
        if skip_noop && next_frame == marker.frame {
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
        self.editor.workspace.seek_sample(next_frame, frames);
        Ok(out)
    }

    /// Universal reset (`0` or `Alt+Click`) on the Sample deck.
    pub(crate) fn reset_sample_deck(
        &mut self,
        (inst, zone, module): (Id, u16, u16),
    ) -> Result<Outcome> {
        match self.sample_ui().toolbar_field() {
            SampleToolbarField::Sensitivity
            | SampleToolbarField::MinGap
            | SampleToolbarField::GridDivisions
            | SampleToolbarField::SnapZero => {
                if let Some(value) = self.sample_ui().default_setting() {
                    self.set_sample_setting(value);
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
                Some(cadence_core::rack::SamplerParams::default().loop_xfade_ms),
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
        let edits = vec![self.sampler_edit(rack_id, zone, module, mutate)?];
        match coalesce {
            Some((key, merge)) => self.commit_coalesced(edits, label, key, merge),
            None => self.commit(edits, label),
        }
    }

    fn sampler_edit(
        &self,
        rack_id: Id,
        zone: u16,
        module: u16,
        mutate: impl FnOnce(&mut SamplerModule),
    ) -> Result<Edit> {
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
        Ok(Edit::UpdateRackVoice { id: rack_id, voice })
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
            for (i, marker) in regions.enumerate() {
                let r_start = marker.start_frame;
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
            let start_step = bar_map.snap_bar_down(u64::from(self.arrange_ui().step)) as u32;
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

        let mut out = self.commit(edits, label)?;
        self.sync_loaded_samples();
        out.samples_changed = true;
        if let Some((node_id, lane_id, placement_id, _)) = created_node {
            self.editor
                .workspace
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
            .host_io()
            .read_bounded(&resolved, MAX_SAMPLE_FILE_BYTES)
            .with_context(|| format!("Failed reading WAV '{}'", resolved.display()))?;
        let base_meta = Some(&sample.meta);
        let meta: SampleMetadata = smp.to_riff_metadata(sample.frames, base_meta);
        let updated =
            update_wav_riff_metadata_bytes(&existing, sample.sample_rate, sample.frames, &meta)?;
        self.io
            .write_atomic(
                &resolved,
                MAX_SAMPLE_FILE_BYTES,
                &updated,
                cadence_core::store::WriteMode::Replace,
            )
            .with_context(|| format!("Failed writing WAV metadata to '{}'", resolved.display()))?;

        // Invalidate cached decode and refresh sample bank so `sample.metadata` reflects the written chunks.
        self.assets.invalidate_samples();
        self.sync_loaded_samples();
        let fname = resolved
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(locator);
        self.set_status(format!(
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
        self.on_authored_song(|app| app.process_authored_sample(instrument, zone, module, op))
    }

    fn process_authored_sample(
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
                    self.sample_ui().cursor_frame(),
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
                    self.sample_ui().cursor_frame(),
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
            .write_atomic(
                &abs_path,
                MAX_SAMPLE_FILE_BYTES,
                &wav_bytes,
                cadence_core::store::WriteMode::CreateNew,
            )
            .with_context(|| format!("Writing processed WAV '{}'", abs_path.display()))?;

        let generated = self.prepare_generated_wav(&abs_path, &rel_path)?;
        updated_smp.path = Some(rel_path.clone());
        let label = format!("{summary_detail} → {rel_path}");
        let edit = self.sampler_edit(instrument, zone, module, |s| *s = updated_smp)?;
        let out = self
            .commit_generated_sample(vec![edit], label, generated)
            .with_context(|| {
                format!(
                    "Could not apply processing · WAV saved at {}",
                    abs_path.display()
                )
            })?;
        if self.focused_sample_target() == Some((instrument, zone, module)) {
            if reset_viewport {
                self.restart_sample_viewport();
            } else {
                self.editor.workspace.reconcile_sample_length(new_frames);
            }
        }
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

    fn sampler_session() -> (App, (Id, u16, u16)) {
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
        let mut app = App::new_in_memory(project, "sampler.json".into()).unwrap();
        app.open_sample_deck_for(rack, zone, module).unwrap();
        (app, (rack, zone, module))
    }

    #[test]
    fn sampler_crossfade_uses_the_same_domain_for_region_edits_and_nudges() {
        let (mut app, target @ (rack, zone, module)) = sampler_session();
        let set = |app: &mut App, ms| {
            app.apply_set_sampler_region(rack, zone, module, None, None, None, None, None, Some(ms))
        };
        let (_, max) = ModuleParam::LoopXfade.range();
        set(&mut app, max - 1.).unwrap();
        app.editor
            .workspace
            .select_sample_field(SampleToolbarField::LoopXfade.index());
        app.nudge_sample_deck((rack, zone, module), 1, true, false)
            .unwrap();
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
        app.reset_sample_deck(target).unwrap();
        let initial = cadence_core::rack::SamplerParams::default().loop_xfade_ms;
        for (coarse, expected) in [(false, initial + 1.0), (true, initial + 6.0)] {
            app.nudge_sample_deck(target, 1, coarse, false).unwrap();
            assert_eq!(
                app.sampler_module_at(rack, zone, module)
                    .unwrap()
                    .loop_xfade_ms,
                expected
            );
        }
    }

    #[test]
    fn enabling_a_loop_sustains_the_voice_and_preserves_explicit_handles() {
        let (mut app, (rack, zone, module)) = sampler_session();
        app.apply_set_sampler_region(
            rack,
            zone,
            module,
            None,
            None,
            Some(SampleLoopMode::Forward),
            Some(24),
            Some(85),
            None,
        )
        .unwrap();
        let looped = app.sampler_module_at(rack, zone, module).unwrap();
        assert!(!looped.one_shot);
        assert_eq!((looped.loop_start, looped.loop_end), (24, 85));
    }
}
