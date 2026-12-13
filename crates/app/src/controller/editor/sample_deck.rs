//! Sample waveform editing and playback.
//! non-destructive crop/loop editing, zero-crossing snapping, transient & equal-grid slicing,
//! active-slice auditioning, one-step Slice-to-Rack-Kit conversion, and lossless RIFF WAV metadata
//! write-back.
use super::*;
use crate::controller::dispatch::RegionChange;
use crate::document::CoalesceKey;
use crate::layout::{Deck, DeckKind, Target};
use cadence_core::dsp::{
    default_zero_snap_radius, detect_grid_slices, detect_transient_slices, snap_to_zero_crossing,
};
use cadence_core::rack::ModuleSampleKey;
use cadence_core::rack::{module_sample_key, ModuleParam, SampleLoopMode, SamplerModule};
use cadence_core::sampler::{SamplePreview, SampleSlice, MAX_SAMPLE_SLICES};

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
            Self::Process(edit) => app.apply(Action::ProcessSample {
                rack,
                zone,
                module,
                edit,
            }),
            Self::BuildKit => app.open_slice_to_kit_picker(rack, zone, module),
            Self::WriteMetadata => {
                app.apply(Action::WriteSampleRiffMetadata { rack, zone, module })
            }
        }
    }
}

pub(crate) const MIN_REGION_FRAMES: usize = 16;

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
        let change = match region {
            SampleRegion::Crop => RegionChange {
                sample_start: handles.start,
                sample_end: handles.end,
                ..Default::default()
            },
            SampleRegion::Loop => RegionChange {
                loop_mode: (sampler.loop_mode == SampleLoopMode::Off)
                    .then_some(SampleLoopMode::Forward),
                loop_start: handles.start,
                loop_end: handles.end,
                ..Default::default()
            },
        };
        self.apply(Request::SampleRegion(
            module_sample_key(rack, zone, module),
            change,
            key,
            true,
        ))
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
        let out = self.apply(Action::SetSamplerSlices {
            rack: inst,
            zone,
            module,
            slices,
        })?;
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
        let out = self.apply(Action::SetSamplerSlices {
            rack: inst,
            zone,
            module,
            slices,
        })?;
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
        self.apply(Action::SetSamplerSlices {
            rack: inst,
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
        let out = self.apply(Action::SetSamplerSlices {
            rack: inst,
            zone,
            module,
            slices,
        })?;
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
        let out = self.apply(Action::SetSamplerSlices {
            rack: inst,
            zone,
            module,
            slices,
        })?;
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
                self.apply(Request::SampleRegion(
                    module_sample_key(inst, zone, module),
                    RegionChange {
                        loop_xfade_ms: Some(next),
                        ..Default::default()
                    },
                    CoalesceKey::SampleLoopXfade {
                        rack: inst,
                        zone,
                        module,
                    },
                    repeat,
                ))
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
        self.apply(Request::MoveSlice {
            target: module_sample_key(inst, zone, module),
            index: idx,
            frame: target_frame,
            gesture: crate::controller::dispatch::SliceGesture::Nudge { repeat },
        })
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
            SampleToolbarField::LoopXfade => self.apply(Action::SetSamplerRegion {
                rack: inst,
                zone,
                module,
                sample_start: None,
                sample_end: None,
                loop_mode: None,
                loop_start: None,
                loop_end: None,
                loop_xfade_ms: Some(cadence_core::rack::SamplerParams::default().loop_xfade_ms),
            }),
            SampleToolbarField::Cursor => self.apply(Action::SetSamplerRegion {
                rack: inst,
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
            app.apply(Action::SetSamplerRegion {
                rack,
                zone,
                module,
                sample_start: None,
                sample_end: None,
                loop_mode: None,
                loop_start: None,
                loop_end: None,
                loop_xfade_ms: Some(ms),
            })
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
        app.apply(Action::SetSamplerRegion {
            rack,
            zone,
            module,
            sample_start: None,
            sample_end: None,
            loop_mode: Some(SampleLoopMode::Forward),
            loop_start: Some(24),
            loop_end: Some(85),
            loop_xfade_ms: None,
        })
        .unwrap();
        let looped = app.sampler_module_at(rack, zone, module).unwrap();
        assert!(!looped.one_shot);
        assert_eq!((looped.loop_start, looped.loop_end), (24, 85));
    }
}
