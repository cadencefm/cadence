//! Shared offline audition and speaker tap reports for all protocol clients.
use super::{ListenRequest, RenderEffectReportDto, RenderRackReportDto, RenderSignalReportDto};
use anyhow::{bail, ensure, Result};
use cadence_app::App;
use cadence_core::dsp::{resample_stereo, StereoSignalMeter};
use cadence_core::material::Project;
use cadence_core::mixer::{LiveFlags, RackRef};
use cadence_core::runtime::{MAX_AUDIO_SAMPLE_RATE, MIN_AUDIO_SAMPLE_RATE};
use cadence_core::store::Destination;
use cadence_engine::audio::{
    render::render_bar_range_report, write_stereo_wav_16bit, RenderSignalReport,
};
use serde::Serialize;
use std::path::Path;

const MAX_LISTEN_BARS: u32 = 256;

impl ListenRequest {
    pub(super) fn validate_sample_rate(&self) -> Result<()> {
        let sample_rate = match *self {
            Self::Bars { sample_rate, .. } | Self::Live { sample_rate, .. } => sample_rate,
        };
        ensure!(
            (MIN_AUDIO_SAMPLE_RATE..=MAX_AUDIO_SAMPLE_RATE).contains(&sample_rate),
            "Listen sample_rate must be between {MIN_AUDIO_SAMPLE_RATE} and {MAX_AUDIO_SAMPLE_RATE} Hz"
        );
        Ok(())
    }
}

/// The only two solo namespaces supported by an offline render.
#[derive(Clone, Copy)]
enum SoloTarget {
    Rack(u64),
    Lane(u64),
}

impl SoloTarget {
    fn parts(self) -> (&'static str, u64) {
        match self {
            Self::Rack(id) => ("rack", id),
            Self::Lane(id) => ("lane", id),
        }
    }

    fn key(self) -> String {
        let (kind, id) = self.parts();
        format!("{kind}:{id}")
    }

    fn resolve(project: &Project, raw: &str) -> Result<Self> {
        let token = raw.trim();
        let (namespace, value) = token
            .split_once(':')
            .filter(|(kind, _)| {
                kind.eq_ignore_ascii_case("rack") || kind.eq_ignore_ascii_case("lane")
            })
            .map_or((None, token), |(kind, value)| (Some(kind), value));
        let parsed = value.parse::<u64>().ok();
        let choices = project
            .racks
            .iter()
            .map(|r| (Self::Rack(r.id), r.name.as_str()))
            .chain(
                project
                    .lanes
                    .iter()
                    .map(|l| (Self::Lane(l.id), l.name.as_str())),
            );
        let matches = |&(target, name): &(Self, &str)| {
            let (kind, id) = target.parts();
            match namespace {
                Some(prefix) => prefix.eq_ignore_ascii_case(kind) && parsed == Some(id),
                None => {
                    !token.is_empty() && (parsed == Some(id) || token.eq_ignore_ascii_case(name))
                }
            }
        };
        let mut found = choices.clone().filter(matches);
        let describe = |(target, name): (Self, &str)| format!("{} ({name})", target.key());
        let Some((first, _)) = found.next() else {
            let available = choices.map(describe).collect::<Vec<_>>();
            ensure!(
                !available.is_empty(),
                "Unknown solo target '{token}': this project has no racks or lanes"
            );
            bail!(
                "Unknown solo target '{token}': choose {}",
                available.join(", ")
            );
        };
        if found.next().is_some() {
            let alternatives = choices.filter(matches).map(describe).collect::<Vec<_>>();
            bail!(
                "Ambiguous solo target '{token}': choose {}",
                alternatives.join(", ")
            );
        }
        Ok(first)
    }

    fn apply(self, flags: &mut LiveFlags) -> Result<()> {
        match self {
            Self::Rack(id) => {
                flags.set_rack_solo(RackRef::Rack(id), true)?;
                flags.set_rack_muted(RackRef::Rack(id), false)?;
            }
            Self::Lane(id) => {
                flags.set_lane_solo(id, true);
                flags.set_lane_muted(id, false);
            }
        }
        Ok(())
    }
}

fn audition_flags(app: &App, solo: &[String]) -> Result<(LiveFlags, Vec<String>)> {
    let mut flags = app.flags().clone();
    let mut keys = Vec::with_capacity(solo.len());
    if !solo.is_empty() {
        flags.solo_lanes.clear();
        flags.solo_racks.clear();
        for token in solo {
            let target = SoloTarget::resolve(app.project(), token)?;
            target.apply(&mut flags)?;
            keys.push(target.key());
        }
    }
    Ok((flags, keys))
}

#[derive(Serialize)]
struct Levels {
    measurement: &'static str,
    frames: u64,
    peak: [f64; 2],
    peak_db: f64,
    rms: [f64; 2],
    rms_db: f64,
    clipped: bool,
    non_finite: bool,
}

impl From<&StereoSignalMeter> for Levels {
    fn from(meter: &StereoSignalMeter) -> Self {
        Self {
            measurement: "pre_conversion",
            frames: meter.frames(),
            peak: meter.peak(),
            peak_db: meter.peak_db(),
            rms: meter.rms(),
            rms_db: meter.rms_db(),
            clipped: meter.clipped(),
            non_finite: meter.non_finite(),
        }
    }
}

#[derive(Serialize)]
struct BarLevels {
    bar: u32,
    #[serde(flatten)]
    levels: Levels,
}

#[derive(Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum Capture<'a> {
    Bars {
        start_bar: u32,
        end_bar: u32,
        solo: &'a [String],
        resolved_solo: Vec<String>,
        bars: Vec<BarLevels>,
        racks: Vec<RenderRackReportDto<'a>>,
        effects: Vec<RenderEffectReportDto>,
    },
    Live {
        source_sample_rate: u32,
        source: Levels,
        dropped_frames: u64,
    },
}

#[derive(Serialize)]
pub(super) struct Report<'a> {
    path: String,
    sample_rate: u32,
    duration_sec: f64,
    #[serde(flatten)]
    levels: Levels,
    full_scale_samples: u64,
    wav: RenderSignalReportDto,
    #[serde(flatten)]
    capture: Capture<'a>,
}

impl<'a> Report<'a> {
    fn new(
        path: &Path,
        sample_rate: u32,
        levels: Levels,
        wav: &RenderSignalReport,
        capture: Capture<'a>,
    ) -> Self {
        Self {
            path: path.display().to_string(),
            sample_rate,
            duration_sec: wav.frames as f64 / f64::from(sample_rate),
            levels,
            full_scale_samples: wav.full_scale_samples,
            wav: wav.into(),
            capture,
        }
    }
}

pub(super) fn live(
    frames: &[[f32; 2]],
    source_sample_rate: u32,
    sample_rate: u32,
    path: &Path,
    dropped_frames: u64,
) -> Result<Report<'static>> {
    let source = StereoSignalMeter::from_frames(frames);
    let resampled;
    let (output, meter) = if source_sample_rate == sample_rate {
        (frames, source)
    } else {
        resampled = resample_stereo(frames, source_sample_rate, sample_rate);
        (
            resampled.as_slice(),
            StereoSignalMeter::from_frames(&resampled),
        )
    };
    // A capture goes where the script said, over the last one.
    let wav = write_stereo_wav_16bit(&Destination::replacing(path), sample_rate, output, true)?;
    Ok(Report::new(
        path,
        sample_rate,
        Levels::from(&meter),
        &wav,
        Capture::Live {
            source_sample_rate,
            source: Levels::from(&source),
            dropped_frames,
        },
    ))
}

pub(super) fn bars(
    app: &App,
    start_bar: u32,
    end_bar: u32,
    solo: &[String],
    sample_rate: u32,
    path: &Path,
) -> Result<serde_json::Value> {
    ensure!(
        start_bar >= 1 && end_bar > start_bar,
        "Invalid bar range {start_bar}..{end_bar}: use 1-based half-open [start_bar..end_bar) (e.g. 1..5)"
    );
    ensure!(
        end_bar - start_bar <= MAX_LISTEN_BARS,
        "Listen range {start_bar}..{end_bar} exceeds maximum {MAX_LISTEN_BARS} bars"
    );
    let (flags, resolved_solo) = audition_flags(app, solo)?;
    let grooves = app.filter_grooves().compiled_bank();
    let score = app.project().compile_with_grooves(&flags, &[], grooves)?;
    let (render, meters) = render_bar_range_report(
        &score,
        &app.project().bar_map(),
        (start_bar - 1) as usize..(end_bar - 1) as usize,
        app.sample_bank(),
        Some(&Destination::replacing(path)),
        sample_rate,
    )?;
    let mut passage = StereoSignalMeter::default();
    let bars = (start_bar..end_bar)
        .zip(&meters)
        .map(|(bar, meter)| {
            passage.merge(meter);
            BarLevels {
                bar,
                levels: meter.into(),
            }
        })
        .collect();
    let mut levels = Levels::from(&passage);
    // The engine silences non-finite samples before exposing float output.
    levels.non_finite |= render.racks.iter().any(|rack| rack.non_finite);
    levels.clipped |= levels.non_finite;
    let capture = Capture::Bars {
        start_bar,
        end_bar,
        solo,
        resolved_solo,
        bars,
        racks: render.racks.iter().map(RenderRackReportDto::from).collect(),
        effects: render
            .effects
            .iter()
            .map(RenderEffectReportDto::from)
            .collect(),
    };
    Ok(serde_json::to_value(Report::new(
        path,
        sample_rate,
        levels,
        &render.output,
        capture,
    ))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_capture_separates_source_overload_resampling_and_pcm_rails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.wav");
        // A Nyquist-frequency signal is removed by the resampler's low-pass filter.
        let frames: Vec<_> = (0..4800)
            .map(|i| [if i % 2 == 0 { 1.25 } else { -1.25 }; 2])
            .collect();
        let report =
            serde_json::to_value(live(&frames, 48_000, 12_000, &path, 0).unwrap()).unwrap();
        assert_eq!(report["source"]["frames"], 4800);
        assert_eq!(report["source"]["clipped"], true);
        assert_eq!(report["frames"], 1200);
        assert_eq!(report["clipped"], false);
        assert_eq!(report["full_scale_samples"], 0);

        let unity = live(&[[1.0, -1.0]; 480], 48_000, 48_000, &path, 0).unwrap();
        assert!(!unity.levels.clipped);
        assert!(unity.wav.full_scale_samples > 0);
    }
}
