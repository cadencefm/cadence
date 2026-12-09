//! Semantic view projection for the dedicated Sample / Waveform deck (`DeckKind::Sample`).
use super::*;
use crate::sample_deck::{
    active_slice_index_for_cursor, effective_sampler_bounds, format_sample_time, is_wav_locator,
    sample_deck_window_with_follow,
};
use crate::state::SampleWaveformCache;
use crate::SampleToolbarField;
use cadence_core::dsp::{
    compute_waveform_peaks_window, sanitize_sample, slice_regions, stereo_mid_f32,
};
use cadence_core::material::Id;
use cadence_core::music::note_name;
use cadence_core::rack::{ModuleKind, SampleLoopMode, MAX_ZONES};
use cadence_core::runtime::{
    AudioInputMode, AudioInputStatus, AudioSnapshot, CapturePhase, InputMonitorMode,
};
use std::path::Path;
use std::sync::Arc;

const WAVEFORM_DETAIL_BINS: usize = 512;
const WAVEFORM_OVERVIEW_BINS: usize = 160;

/// Compute `(min, max)` peak bins and parallel RMS envelope bins in one single pass
/// over `[start_frame, end_frame)` using `cadence_core::dsp::stereo_mid_f32`.
fn compute_waveform_peaks_and_rms_window(
    left: &[f32],
    right: Option<&[f32]>,
    start_frame: usize,
    end_frame: usize,
    max_bins: usize,
) -> (Vec<(f32, f32)>, Vec<f32>) {
    let total = left.len();
    if total == 0 || max_bins == 0 {
        return (Vec::new(), Vec::new());
    }
    let start = start_frame.min(total.saturating_sub(1));
    let end = end_frame.clamp(start + 1, total);
    let span = end - start;
    let bins = max_bins.min(span).max(1);
    let mut peaks = Vec::with_capacity(bins);
    let mut rms_bins = Vec::with_capacity(bins);
    for b in 0..bins {
        let s = start + b * span / bins;
        let e = (start + (b + 1) * span / bins).max(s + 1).min(end);
        let mut lo = 0.0_f32;
        let mut hi = 0.0_f32;
        let mut sum_sq = 0.0_f64;
        for i in s..e {
            let l = left.get(i).copied().unwrap_or(0.0);
            let mono = match right {
                Some(r) => stereo_mid_f32([l, r.get(i).copied().unwrap_or(l)]),
                None => sanitize_sample(l),
            };
            lo = lo.min(mono);
            hi = hi.max(mono);
            let mf = f64::from(mono);
            sum_sq += mf * mf;
        }
        let rms = (sum_sq / (e - s).max(1) as f64).sqrt().clamp(0.0, 1.0) as f32;
        peaks.push((lo, hi));
        rms_bins.push(rms);
    }
    (peaks, rms_bins)
}

fn format_duration_short(frames: usize, sample_rate: u32) -> String {
    if sample_rate == 0 {
        return format!("{frames}f");
    }
    let secs = frames as f64 / f64::from(sample_rate);
    if secs < 1.0 {
        format!("{:.0}ms", secs * 1000.0)
    } else if secs < 10.0 {
        format!("{secs:.2}s")
    } else {
        format!("{secs:.1}s")
    }
}

fn format_frame_range(start: usize, end: usize, sample_rate: u32) -> String {
    format!(
        "{}–{}",
        format_sample_time(start, sample_rate),
        format_sample_time(end, sample_rate)
    )
}

/// Live hardware input & active recording waveform monitor projection inside `DeckKind::Sample`.
#[derive(Clone, Debug)]
pub struct SampleRecordMonitorView {
    pub phase: CapturePhase,
    pub input_running: bool,
    pub device_name: String,
    pub target_label: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub input_mode: AudioInputMode,
    pub monitor_mode: InputMonitorMode,
    pub monitoring: bool,
    pub peak_left: f32,
    pub peak_right: f32,
    pub hold_left: f32,
    pub hold_right: f32,
    pub meter: super::StereoMeterNorms,
    pub peak_db_labels: [String; 2],
    pub clipped: bool,
    pub digital_silence: bool,
    pub captured_frames: u64,
    pub dropped_frames: u64,
    pub elapsed_secs: f64,
    pub target_secs: Option<f64>,
    pub punch_in_label: Option<String>,
    pub live_scope: Vec<f32>,
    pub recording_peaks: Vec<(f32, f32)>,
}

#[derive(Clone, Debug)]
pub struct SampleSliceView {
    pub index: usize,
    pub frame: usize,
    pub end_frame: usize,
    pub label: Option<String>,
    pub duration_label: String,
    pub midi_note: Option<u8>,
    pub midi_note_label: Option<String>,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct SampleDeckView {
    pub instrument_id: Id,
    pub zone_id: u16,
    pub module_id: u16,
    pub instrument_name: String,
    pub zone_name: String,
    pub module_name: String,
    pub sample_path: Option<String>,
    pub sample_name: String,
    pub loaded: bool,
    pub load_error: Option<String>,
    pub is_wav_file: bool,
    pub has_riff_cues: bool,
    pub riff_sync_dirty: bool,
    pub sample_rate: u32,
    pub channels: u8,
    pub total_frames: usize,
    pub bpm: f64,
    pub steps_per_bar: u8,
    pub sample_start: usize,
    pub sample_end: usize,
    pub loop_mode: SampleLoopMode,
    pub loop_start: usize,
    pub loop_end: usize,
    pub loop_xfade_ms: f32,
    pub root_midi: u8,
    pub view_start_frame: usize,
    pub view_end_frame: usize,
    pub zoom: f32,
    pub cursor_frame: usize,
    pub peaks: Vec<(f32, f32)>,
    /// Parallel RMS envelope (`0.0..=1.0`, 1:1 with `peaks`) for dual-layer studio waveform rendering.
    pub rms_peaks: Vec<f32>,
    pub overview_peaks: Vec<(f32, f32)>,
    pub cursor_time_label: String,
    pub duration_label: String,
    pub root_note_label: String,
    pub loop_range_label: String,
    pub crop_range_label: String,
    pub slices: Vec<SampleSliceView>,
    pub active_slice_idx: Option<usize>,
    pub toolbar_field: SampleToolbarField,
    pub sensitivity: f32,
    pub min_gap_ms: f32,
    pub grid_divisions: usize,
    pub snap_zero: bool,
    pub record_monitor: Option<Box<SampleRecordMonitorView>>,
}

impl App {
    fn build_sample_record_monitor(
        &self,
        snapshot: &AudioSnapshot,
        default_target_label: &str,
        sample_loaded: bool,
    ) -> Option<Box<SampleRecordMonitorView>> {
        let inp = snapshot.input;
        let phase = if self.recording.phase != CapturePhase::Idle {
            self.recording.phase
        } else {
            inp.capture_phase
        };
        let input_running = inp.status == AudioInputStatus::Running;
        if phase == CapturePhase::Idle && (sample_loaded || !input_running) {
            return None;
        }
        let sample_rate = inp
            .sample_rate
            .max(self.recording.input_sample_rate)
            .max(self.devices.inventory.active_input_sample_rate);
        let captured_frames = self.recording.captured_frames.max(inp.captured_frames);
        let dropped_frames = self.recording.dropped_frames.max(inp.dropped_frames);
        let elapsed_secs = if sample_rate > 0 {
            captured_frames as f64 / f64::from(sample_rate)
        } else {
            0.0
        };
        let (target_label, target_secs, punch_in_label) =
            if let Some(req) = &self.recording.active_request {
                let target_secs = req
                    .punch_out_abs_step
                    .filter(|&end| end > req.punch_in_abs_step)
                    .map(|end| {
                        let project = self.doc.project();
                        let horizon = project.arrangement_steps().max(1) as u64;
                        let span = end - req.punch_in_abs_step;
                        let full_loops = span / horizon;
                        let rem = span % horizon;
                        let loop_secs = if full_loops > 0 {
                            (0..horizon)
                                .map(|s| 60.0 / (project.tempo_at(s, &[]).max(1.0) * 4.0))
                                .sum::<f64>()
                                * (full_loops as f64)
                        } else {
                            0.0
                        };
                        let rem_secs: f64 = (0..rem)
                            .map(|offset| {
                                let abs_step = req.punch_in_abs_step + offset;
                                let song_step = self
                                    .song_position_opt(abs_step)
                                    .unwrap_or(abs_step % horizon);
                                60.0 / (project.tempo_at(song_step, &[]).max(1.0) * 4.0)
                            })
                            .sum();
                        loop_secs + rem_secs
                    });
                let punch = (phase == CapturePhase::Armed)
                    .then(|| self.transport_step_position_label(req.punch_in_abs_step));
                (req.instrument_name.clone(), target_secs, punch)
            } else {
                (default_target_label.to_string(), None, None)
            };
        let device_name = self
            .devices
            .inventory
            .active_input
            .clone()
            .or_else(|| self.config.audio_input_device.clone())
            .unwrap_or_else(|| "Audio Input".into());
        Some(Box::new(SampleRecordMonitorView {
            phase,
            input_running,
            device_name,
            target_label,
            sample_rate,
            channels: inp.channels.max(if input_running { 2 } else { 0 }),
            input_mode: if input_running {
                inp.mode
            } else {
                self.config.audio_input_mode
            },
            monitor_mode: if input_running {
                inp.monitor_mode
            } else {
                self.config.audio_input_monitor
            },
            monitoring: inp.monitoring,
            peak_left: inp.peak[0],
            peak_right: inp.peak[1],
            hold_left: inp.peak_hold[0],
            hold_right: inp.peak_hold[1],
            meter: super::StereoMeterNorms::from_peaks_and_holds(inp.peak, inp.peak_hold),
            peak_db_labels: [
                cadence_core::dsp::format_db_fixed(inp.peak_hold[0].max(inp.peak[0])),
                cadence_core::dsp::format_db_fixed(inp.peak_hold[1].max(inp.peak[1])),
            ],
            clipped: inp.clipped,
            digital_silence: inp.digital_silence,
            captured_frames,
            dropped_frames,
            elapsed_secs,
            target_secs,
            punch_in_label,
            live_scope: super::instrument::sanitize_wave(&snapshot.input_waveform),
            recording_peaks: self.recording.live_peaks.clone(),
        }))
    }

    pub(super) fn build_sample_deck_view(
        &self,
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
        snapshot: &AudioSnapshot,
    ) -> SampleDeckView {
        let inst = self.instrument(instrument_id);
        let zone = inst.and_then(|i| i.rack.zone(zone_id));
        let module = zone.and_then(|z| z.module(module_id));
        let smp = module.and_then(|m| match &m.kind {
            ModuleKind::Sampler(s) => Some(s),
            _ => None,
        });

        let instrument_name = inst.map_or_else(|| "Sampler".into(), |i| i.name.clone());
        let zone_name = zone.map_or_else(|| "Zone".into(), |z| z.name.clone());
        let module_name = module.map_or_else(|| "Sampler".into(), |m| m.name.clone());
        let sample_path = smp.and_then(|s| s.path.clone());
        let query_step = self.live_query_time(snapshot).max(0.0).floor() as u64;
        let bpm = self.project().tempo_at(query_step, self.live.live_values());
        let steps_per_bar = self.project().time_signature_at(query_step).steps_per_bar() as u8;
        let sample = self.loaded_sample_for(instrument_id, zone_id, module_id);

        let load_error = sample_path.as_deref().and_then(|locator| {
            self.assets
                .issues
                .iter()
                .find(|iss| {
                    iss.instrument_id == instrument_id && iss.path.as_deref() == Some(locator)
                })
                .map(|iss| iss.message.clone())
        });

        let default_target_label = format!("{instrument_name} › {zone_name}");
        let record_monitor =
            self.build_sample_record_monitor(snapshot, &default_target_label, sample.is_some());

        let Some(smp) = smp else {
            return SampleDeckView {
                instrument_id,
                zone_id,
                module_id,
                instrument_name,
                zone_name,
                module_name,
                sample_path,
                sample_name: "(missing sampler)".into(),
                loaded: false,
                load_error,
                is_wav_file: false,
                has_riff_cues: false,
                riff_sync_dirty: false,
                sample_rate: 0,
                channels: 0,
                total_frames: 0,
                bpm,
                steps_per_bar,
                sample_start: 0,
                sample_end: 0,
                loop_mode: SampleLoopMode::Off,
                loop_start: 0,
                loop_end: 0,
                loop_xfade_ms: 4.0,
                root_midi: 60,
                view_start_frame: 0,
                view_end_frame: 0,
                zoom: 1.0,
                cursor_frame: 0,
                peaks: Vec::new(),
                rms_peaks: Vec::new(),
                overview_peaks: Vec::new(),
                cursor_time_label: "0f".into(),
                duration_label: "—".into(),
                root_note_label: note_name(60),
                loop_range_label: "Off".into(),
                crop_range_label: "—".into(),
                slices: Vec::new(),
                active_slice_idx: None,
                toolbar_field: self.sample_ui.toolbar_field,
                sensitivity: self.sample_ui.sensitivity,
                min_gap_ms: self.sample_ui.min_gap_ms,
                grid_divisions: self.sample_ui.grid_divisions,
                snap_zero: self.sample_ui.snap_zero,
                record_monitor,
            };
        };

        let Some(sample) = sample else {
            let sample_name = sample_path
                .as_deref()
                .and_then(|p| Path::new(p).file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("No sample loaded")
                .to_string();
            return SampleDeckView {
                instrument_id,
                zone_id,
                module_id,
                instrument_name,
                zone_name,
                module_name,
                is_wav_file: is_wav_locator(sample_path.as_deref()),
                sample_path,
                sample_name,
                loaded: false,
                load_error,
                has_riff_cues: false,
                riff_sync_dirty: false,
                sample_rate: 0,
                channels: 0,
                total_frames: 0,
                bpm,
                steps_per_bar,
                sample_start: smp.sample_start,
                sample_end: smp.sample_end,
                loop_mode: smp.loop_mode,
                loop_start: smp.loop_start,
                loop_end: smp.loop_end,
                loop_xfade_ms: smp.loop_xfade_ms,
                root_midi: smp.root_midi,
                view_start_frame: 0,
                view_end_frame: 0,
                zoom: 1.0,
                cursor_frame: 0,
                peaks: Vec::new(),
                rms_peaks: Vec::new(),
                overview_peaks: Vec::new(),
                cursor_time_label: "0f".into(),
                duration_label: "—".into(),
                root_note_label: note_name(smp.root_midi),
                loop_range_label: "Off".into(),
                crop_range_label: "—".into(),
                slices: Vec::new(),
                active_slice_idx: None,
                toolbar_field: self.sample_ui.toolbar_field,
                sensitivity: self.sample_ui.sensitivity,
                min_gap_ms: self.sample_ui.min_gap_ms,
                grid_divisions: self.sample_ui.grid_divisions,
                snap_zero: self.sample_ui.snap_zero,
                record_monitor,
            };
        };

        let target = (instrument_id, zone_id, module_id);
        let total_frames = sample.frames;
        let (sample_start, sample_end) = effective_sampler_bounds(smp, total_frames);
        let loop_start = smp.loop_start.min(total_frames.saturating_sub(1));
        let loop_end = if smp.loop_end == 0 {
            sample_end
        } else {
            smp.loop_end
                .clamp(loop_start.saturating_add(1), total_frames)
        };
        let cursor_frame = self
            .sample_ui
            .cursor_frame
            .min(total_frames.saturating_sub(1));
        let zoom = self.sample_ui.zoom;
        let prev_start = if self.sample_ui.last_target == Some(target) {
            self.sample_ui.view_start_frame
        } else {
            0
        };
        let (view_start_frame, view_end_frame) = sample_deck_window_with_follow(
            self.sample_ui.view_follow_cursor.then_some(cursor_frame),
            total_frames,
            zoom,
            prev_start,
        );

        let (peaks, rms_peaks, overview_peaks) = {
            let mut slot = self.sample_ui.waveform_cache.borrow_mut();
            let same_sample = slot.as_ref().is_some_and(|c| {
                c.target == target
                    && c.total_frames == total_frames
                    && c.sample
                        .upgrade()
                        .is_some_and(|prev| Arc::ptr_eq(&prev, &sample))
            });
            if same_sample
                && slot.as_ref().is_some_and(|c| {
                    c.view_start_frame == view_start_frame && c.view_end_frame == view_end_frame
                })
            {
                let c = slot.as_ref().expect("checked");
                (
                    c.detail_peaks.to_vec(),
                    c.detail_rms.to_vec(),
                    c.overview_peaks.to_vec(),
                )
            } else {
                let (detail_peaks_vec, detail_rms_vec) = compute_waveform_peaks_and_rms_window(
                    &sample.left,
                    sample.right.as_deref(),
                    view_start_frame,
                    view_end_frame,
                    WAVEFORM_DETAIL_BINS,
                );
                let overview_arc: Arc<[(f32, f32)]> = if same_sample {
                    Arc::clone(&slot.as_ref().expect("checked").overview_peaks)
                } else if sample.peaks.len() <= WAVEFORM_OVERVIEW_BINS {
                    Arc::from(sample.peaks.as_ref())
                } else {
                    Arc::from(compute_waveform_peaks_window(
                        &sample.left,
                        sample.right.as_deref(),
                        0,
                        total_frames,
                        WAVEFORM_OVERVIEW_BINS,
                    ))
                };
                let detail_peaks_arc: Arc<[(f32, f32)]> = Arc::from(detail_peaks_vec.as_slice());
                let detail_rms_arc: Arc<[f32]> = Arc::from(detail_rms_vec.as_slice());
                let overview_vec = overview_arc.to_vec();
                *slot = Some(SampleWaveformCache {
                    target,
                    sample: Arc::downgrade(&sample),
                    total_frames,
                    view_start_frame,
                    view_end_frame,
                    detail_peaks: detail_peaks_arc,
                    detail_rms: detail_rms_arc,
                    overview_peaks: overview_arc,
                });
                (detail_peaks_vec, detail_rms_vec, overview_vec)
            }
        };

        let cursor_time_label = format_sample_time(cursor_frame, sample.sample_rate);
        let duration_label = format_duration_short(total_frames, sample.sample_rate);
        let root_note_label = note_name(smp.root_midi);
        let loop_range_label = if smp.loop_mode == SampleLoopMode::Off || total_frames == 0 {
            "Off".into()
        } else {
            format_frame_range(loop_start, loop_end, sample.sample_rate)
        };
        let crop_range_label = if total_frames == 0 {
            "—".into()
        } else {
            format_frame_range(sample_start, sample_end, sample.sample_rate)
        };

        let regions = slice_regions(&smp.slices, sample_start, sample_end);
        let active_slice_idx = if smp.slices.is_empty() {
            None
        } else {
            active_slice_index_for_cursor(&regions, cursor_frame)
        };
        let slices: Vec<SampleSliceView> = if smp.slices.is_empty() {
            Vec::new()
        } else {
            regions
                .iter()
                .enumerate()
                .map(|(i, &(rs, re, lbl))| {
                    let midi_note = (i < MAX_ZONES).then_some((36 + i).min(127) as u8);
                    SampleSliceView {
                        index: i,
                        frame: rs,
                        end_frame: re,
                        label: lbl.map(str::to_string),
                        duration_label: format_duration_short(
                            re.saturating_sub(rs),
                            sample.sample_rate,
                        ),
                        midi_note,
                        midi_note_label: midi_note.map(note_name),
                        active: active_slice_idx == Some(i),
                    }
                })
                .collect()
        };

        let is_wav_file = is_wav_locator(sample_path.as_deref())
            || sample
                .resolved_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
        let has_riff_cues = !sample.meta.slices.is_empty();
        let disk_meta = &sample.meta;
        let current_meta = smp.to_riff_metadata(total_frames, Some(disk_meta));
        let riff_sync_dirty = is_wav_file
            && (current_meta.slices != disk_meta.slices
                || current_meta.loop_mode != disk_meta.loop_mode
                || (current_meta.loop_mode != SampleLoopMode::Off
                    && (current_meta.loop_start != disk_meta.loop_start
                        || current_meta.loop_end != disk_meta.loop_end)));

        SampleDeckView {
            instrument_id,
            zone_id,
            module_id,
            instrument_name,
            zone_name,
            module_name,
            sample_path,
            sample_name: sample.name.clone(),
            loaded: true,
            load_error,
            is_wav_file,
            has_riff_cues,
            riff_sync_dirty,
            sample_rate: sample.sample_rate,
            channels: sample.channels,
            total_frames,
            bpm,
            steps_per_bar,
            sample_start,
            sample_end,
            loop_mode: smp.loop_mode,
            loop_start,
            loop_end,
            loop_xfade_ms: smp.loop_xfade_ms,
            root_midi: smp.root_midi,
            view_start_frame,
            view_end_frame,
            zoom,
            cursor_frame,
            peaks,
            rms_peaks,
            overview_peaks,
            cursor_time_label,
            duration_label,
            root_note_label,
            loop_range_label,
            crop_range_label,
            slices,
            active_slice_idx,
            toolbar_field: self.sample_ui.toolbar_field,
            sensitivity: self.sample_ui.sensitivity,
            min_gap_ms: self.sample_ui.min_gap_ms,
            grid_divisions: self.sample_ui.grid_divisions,
            snap_zero: self.sample_ui.snap_zero,
            record_monitor,
        }
    }
}
