//! Per-tile sample navigation and slicing preferences. Only cursor movement
//! or explicit framing reattaches the waveform after the user pans it.
use super::{DeckKind, TileId, Workspace};
use crate::{state, Id, SampleToolbarField};
use cadence_core::dsp::{MAX_TRANSIENT_GAP_MS, MIN_TRANSIENT_GAP_MS};
use std::ops::RangeInclusive;

const MIN_VISIBLE_FRAMES: usize = 32;
const PAN_FRACTION: f32 = 0.1;
const WHEEL_DEAD_ZONE: f32 = 1e-4;
pub(crate) const GRID_DIVISIONS: RangeInclusive<usize> = 2..=32;

/// Sample Lens viewport, slicing analysis parameters, and edit cursor.
#[derive(Clone, Debug, PartialEq)]
pub struct SampleDeckUiState {
    cursor_frame: usize,
    /// Horizontal waveform zoom (`1.0` = full sample, up to `128.0` = fine sample inspection).
    zoom: f32,
    /// Vertical waveform amplitude magnification (`0.5..=4.0`, default `1.0`).
    v_zoom: f32,
    /// Leftmost visible frame index for smooth horizontal scrolloff.
    view_start_frame: usize,
    /// True when `view_start_frame` clamps around `cursor_frame`; `false` during free viewport pan.
    view_follow_cursor: bool,
    /// Transient detector sensitivity (`0.0..=1.0`, higher detects softer hits).
    sensitivity: f32,
    /// Refractory gap in milliseconds, bounded by the transient detector.
    min_gap_ms: f32,
    /// Equal-grid slice count (`2..=32`).
    grid_divisions: usize,
    /// Snap new/adjusted crop, loop, and slice boundaries to nearest zero-crossing.
    snap_zero: bool,
    /// Active bottom-toolbar control.
    toolbar_field: SampleToolbarField,
    /// Last projected `(rack, zone, module)` target so switching targets resets zoom/cursor cleanly.
    last_target: Option<(Id, u16, u16)>,
}

impl Default for SampleDeckUiState {
    fn default() -> Self {
        Self {
            cursor_frame: 0,
            zoom: 1.0,
            v_zoom: 1.0,
            view_start_frame: 0,
            view_follow_cursor: true,
            sensitivity: 0.55,
            min_gap_ms: 50.0,
            grid_divisions: 8,
            snap_zero: true,
            toolbar_field: SampleToolbarField::Cursor,
            last_target: None,
        }
    }
}

pub(crate) enum SampleZoom {
    Fit,
    Scale { factor: f32, frames: usize },
    Amplitude(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SampleSetting {
    Sensitivity(f32),
    MinGap(f32),
    GridDivisions(usize),
    SnapZero(bool),
}

impl SampleDeckUiState {
    pub(crate) const MAX_ZOOM: f32 = 128.0;
    pub fn cursor_frame(&self) -> usize {
        self.cursor_frame
    }
    pub fn zoom(&self) -> f32 {
        self.zoom
    }
    pub fn v_zoom(&self) -> f32 {
        self.v_zoom
    }
    pub fn view_start_frame(&self) -> usize {
        self.view_start_frame
    }
    pub fn view_follow_cursor(&self) -> bool {
        self.view_follow_cursor
    }
    pub fn sensitivity(&self) -> f32 {
        self.sensitivity
    }
    pub fn min_gap_ms(&self) -> f32 {
        self.min_gap_ms
    }
    pub fn grid_divisions(&self) -> usize {
        self.grid_divisions
    }
    pub fn snap_zero(&self) -> bool {
        self.snap_zero
    }
    pub fn toolbar_field(&self) -> SampleToolbarField {
        self.toolbar_field
    }
    pub fn last_target(&self) -> Option<(Id, u16, u16)> {
        self.last_target
    }
    fn visible_frames(&self, total: usize) -> usize {
        ((total as f64 / f64::from(self.zoom)).round() as usize)
            .clamp(MIN_VISIBLE_FRAMES.min(total), total)
    }

    /// Keep a tenth of the window on each side of the cursor while following.
    pub(crate) fn window(&self, total: usize) -> (usize, usize) {
        let visible = self.visible_frames(total);
        let max_start = total - visible;
        let mut start = self.view_start_frame.min(max_start);
        if self.view_follow_cursor && max_start != 0 {
            let cursor = self.cursor_frame.min(total - 1);
            let margin = visible / 10;
            let left = cursor.saturating_sub(visible - margin - 1);
            let right = cursor.saturating_sub(margin);
            start = start.clamp(left, right).min(max_start);
        }
        (start, start + visible)
    }

    fn select_frame(&mut self, frame: usize, total: usize) {
        // Markers can be edited on sampler modules without a decoded buffer.
        self.cursor_frame = if total == 0 {
            frame
        } else {
            frame.min(total - 1)
        };
        self.view_follow_cursor = true;
        self.view_start_frame = self.window(total).0;
    }

    fn fit_time(&mut self) {
        self.zoom = 1.0;
        self.view_start_frame = 0;
        self.view_follow_cursor = true;
    }

    fn setting(&self, field: SampleToolbarField) -> Option<SampleSetting> {
        match field {
            SampleToolbarField::Sensitivity => Some(SampleSetting::Sensitivity(self.sensitivity)),
            SampleToolbarField::MinGap => Some(SampleSetting::MinGap(self.min_gap_ms)),
            SampleToolbarField::GridDivisions => {
                Some(SampleSetting::GridDivisions(self.grid_divisions))
            }
            SampleToolbarField::SnapZero => Some(SampleSetting::SnapZero(self.snap_zero)),
            SampleToolbarField::LoopXfade | SampleToolbarField::Cursor => None,
        }
    }

    pub(crate) fn nudged_setting(&self, dir: i8, coarse: bool) -> Option<SampleSetting> {
        let sign = if dir < 0 { -1.0 } else { 1.0 };
        Some(match self.setting(self.toolbar_field)? {
            SampleSetting::Sensitivity(value) => {
                SampleSetting::Sensitivity(value + sign * if coarse { 0.15 } else { 0.05 })
            }
            SampleSetting::MinGap(value) => {
                SampleSetting::MinGap(value + sign * if coarse { 50.0 } else { 10.0 })
            }
            SampleSetting::GridDivisions(value) => {
                let delta = if coarse { 4 } else { 1 };
                SampleSetting::GridDivisions(value.saturating_add_signed(if dir < 0 {
                    -delta
                } else {
                    delta
                }))
            }
            SampleSetting::SnapZero(value) => SampleSetting::SnapZero(!value),
        })
    }

    pub(crate) fn default_setting(&self) -> Option<SampleSetting> {
        Self::default().setting(self.toolbar_field)
    }
}

impl Workspace {
    pub(crate) fn sample(&self) -> &SampleDeckUiState {
        self.lens_at(DeckKind::Sample, None)
            .map_or(&self.fallback_sample, |deck| &deck.state.sample)
    }

    fn active_sample(&mut self) -> &mut SampleDeckUiState {
        self.layout
            .active_tile_id_for_kind(DeckKind::Sample)
            .and_then(|id| self.layout.deck_mut(id))
            .map_or(&mut self.fallback_sample, |deck| &mut deck.state.sample)
    }

    fn sample_at(&mut self, tile: Option<TileId>) -> Option<&mut SampleDeckUiState> {
        match tile {
            Some(tile) => self
                .layout
                .deck_mut(tile)
                .filter(|deck| deck.kind == DeckKind::Sample)
                .map(|deck| &mut deck.state.sample),
            None => Some(self.active_sample()),
        }
    }

    pub(crate) fn open_sample(&mut self, target: (Id, u16, u16), frames: usize, start: usize) {
        let sample = self.active_sample();
        if sample.last_target != Some(target) {
            sample.last_target = Some(target);
            sample.fit_time();
            sample.select_frame(start.min(frames.saturating_sub(1)), frames);
        }
    }

    pub(crate) fn restart_sample(&mut self) {
        let sample = self.active_sample();
        sample.fit_time();
        sample.cursor_frame = 0;
    }

    pub(crate) fn reconcile_sample_length(&mut self, frames: usize) {
        let sample = self.active_sample();
        sample.cursor_frame = sample.cursor_frame.min(frames.saturating_sub(1));
        sample.view_start_frame = sample.window(frames).0;
    }

    pub(crate) fn seek_sample(&mut self, frame: usize, total: usize) {
        self.active_sample().select_frame(frame, total);
    }

    pub(crate) fn zoom_sample(&mut self, tile: Option<TileId>, zoom: SampleZoom) -> Option<f32> {
        let sample = self.sample_at(tile)?;
        match zoom {
            SampleZoom::Fit => {
                sample.fit_time();
                sample.v_zoom = 1.0;
            }
            SampleZoom::Scale { factor, frames } => {
                sample.zoom =
                    state::scaled_zoom(sample.zoom, factor, 1.0, SampleDeckUiState::MAX_ZOOM);
                let visible = sample.visible_frames(frames);
                sample.view_start_frame = sample
                    .cursor_frame
                    .saturating_sub(visible / 2)
                    .min(frames - visible);
            }
            SampleZoom::Amplitude(factor) => {
                sample.v_zoom = state::scaled_zoom(
                    sample.v_zoom,
                    factor,
                    state::SAMPLE_V_ZOOM_MIN,
                    state::SAMPLE_V_ZOOM_MAX,
                );
                return Some(sample.v_zoom);
            }
        }
        Some(sample.zoom)
    }

    pub(crate) fn pan_sample(
        &mut self,
        tile: Option<TileId>,
        total: usize,
        horizontal: f32,
        vertical: f32,
    ) {
        let Some(sample) = self.sample_at(tile) else {
            return;
        };
        let Some(pan) = [horizontal, vertical]
            .into_iter()
            .find(|p| p.is_finite() && p.abs() >= WHEEL_DEAD_ZONE)
        else {
            return;
        };
        let (start, end) = sample.window(total);
        let visible = end - start;
        if visible >= total {
            return;
        }
        let delta = (visible as f32 * PAN_FRACTION * pan).round() as isize;
        let delta = if delta == 0 {
            pan.signum() as isize
        } else {
            delta
        };
        sample.view_start_frame = start.saturating_add_signed(delta).min(total - visible);
        sample.view_follow_cursor = false;
    }

    pub(crate) fn select_sample_field(&mut self, index: usize) -> Option<SampleToolbarField> {
        let field = *SampleToolbarField::ALL.get(index)?;
        self.active_sample().toolbar_field = field;
        Some(field)
    }

    pub(crate) fn apply_sample_setting(&mut self, setting: SampleSetting) -> String {
        let sample = self.active_sample();
        match setting {
            SampleSetting::Sensitivity(value) => {
                sample.sensitivity = cadence_core::dsp::sanitize_clamp_f32(
                    value,
                    0.0,
                    1.0,
                    SampleDeckUiState::default().sensitivity,
                );
                format!("Transient sensitivity → {:.0}%", sample.sensitivity * 100.0)
            }
            SampleSetting::MinGap(value) => {
                sample.min_gap_ms = cadence_core::dsp::sanitize_clamp_f32(
                    value,
                    MIN_TRANSIENT_GAP_MS,
                    MAX_TRANSIENT_GAP_MS,
                    SampleDeckUiState::default().min_gap_ms,
                );
                format!("Transient min gap → {:.0}ms", sample.min_gap_ms)
            }
            SampleSetting::GridDivisions(value) => {
                sample.grid_divisions = value.clamp(*GRID_DIVISIONS.start(), *GRID_DIVISIONS.end());
                format!("Grid divisions → {}", sample.grid_divisions)
            }
            SampleSetting::SnapZero(value) => {
                sample.snap_zero = value;
                format!(
                    "Sample zero-crossing snap → {}",
                    if value { "ON" } else { "OFF" }
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Deck, SplitAxis};
    use crate::Project;

    #[test]
    fn stale_sample_gestures_leave_the_other_lens_and_the_default_window_alone() {
        let mut workspace = Workspace::new(&Project::demo());
        let wrong_kind = workspace.layout.focus();
        let sample = workspace
            .split_deck(
                wrong_kind,
                SplitAxis::Horizontal,
                Deck::song(DeckKind::Sample),
            )
            .unwrap();
        workspace
            .zoom_sample(
                Some(sample),
                SampleZoom::Scale {
                    factor: 2.,
                    frames: 2000,
                },
            )
            .unwrap();
        let snapshot = workspace.sample().clone();
        for obsolete in [wrong_kind, TileId(u32::MAX)] {
            assert!(workspace
                .zoom_sample(Some(obsolete), SampleZoom::Amplitude(2.))
                .is_none());
            assert!(workspace
                .zoom_sample(Some(obsolete), SampleZoom::Fit)
                .is_none());
            workspace.pan_sample(Some(obsolete), 2000, 1., 0.);
        }
        assert_eq!(workspace.sample(), &snapshot);
        assert_eq!(workspace.fallback_sample, SampleDeckUiState::default());
    }
}
