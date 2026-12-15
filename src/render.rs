//! A song rendered to a file, with no session, no device and no clock: what is kept is
//! read, compiled whole, played by the engine as fast as it goes, and written.
//!
//! The file holds what the engine played and nothing else. It stops where the song
//! does, so whatever is still sounding there is cut off as it stands.

use cadence_audio_codec::{Unwritten, RATES};
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_eval::song::Uncompiled;
use cadence_eval::walk::Walk;
use cadence_model::store::{SongStore, StoreError, Unread};
use cadence_notation::spec::Span;
use cadence_notation::unit::{Gain, Seconds, Unit};
use cadence_sound::mixer::LiveFlags;
use cadence_store::Disk;
use std::fmt;
use std::path::Path;

/// What a render came to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rendered {
    pub frames: usize,
    pub rate: u32,
    /// The loudest sample of it, before the file held it to full scale.
    pub peak: f32,
    /// How many notes were not played because too many were waiting for their frame
    /// at once.
    pub lost: u32,
}

impl fmt::Display for Rendered {
    /// What the command line says of a render: `90000 frames, 1.88 s at 48000 Hz,
    /// peak -3.2 dBFS`, and anything about it that is not as written.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seconds = self.frames as f32 / self.rate as f32;
        let seconds = Seconds.write(seconds, Span::new(0.0, seconds));
        let (frames, rate, peak) = (self.frames, self.rate, Gain::level(self.peak));
        write!(
            out,
            "{frames} frames, {seconds} at {rate} Hz, peak {peak} dBFS"
        )?;
        if self.peak > 1.0 {
            write!(out, ", held to full scale")?;
        }
        match self.lost {
            0 => Ok(()),
            lost => write!(out, ", {lost} notes not played"),
        }
    }
}

/// Why a song was not rendered. Nothing is written of a song that is not rendered.
#[derive(Clone, Debug, PartialEq)]
pub enum Unrendered {
    /// A WAV is not written at this rate.
    Rate(u32),
    /// The song was not read.
    Song(StoreError),
    /// The song names things that were not read, so it would not sound as written.
    Names(Vec<Unread>),
    /// The song does not compile.
    Uncompiled(Uncompiled),
    /// The song lasts no time at all.
    Empty,
    /// The WAV was not written.
    Unwritten(StoreError<Unwritten>),
}

/// Renders the song kept at `song`, as it sounds with nothing muted or soloed by
/// hand, to a WAV at `out`.
pub fn render(disk: &Disk, song: &Path, out: &Path, rate: u32) -> Result<Rendered, Unrendered> {
    if !RATES.contains(&rate) {
        return Err(Unrendered::Rate(rate));
    }
    let kept = disk.open(song).map_err(Unrendered::Song)?;
    if !kept.unread.is_empty() {
        return Err(Unrendered::Names(kept.unread));
    }
    let mut walk = Walk::new(kept.project.parts(), &kept.grooves);
    let score = walk.song(&LiveFlags::default());
    let score = score.map_err(Unrendered::Uncompiled)?;

    let (mut left, mut right) = (Vec::new(), Vec::new());
    let stretch = (0, score.steps() as u64);
    let samples = kept.samples.into_iter().collect();
    let played = cadence_engine::render::render(score, samples, f64::from(rate), stretch, |run| {
        left.extend(run.iter().map(|frame| frame[0]));
        right.extend(run.iter().map(|frame| frame[1]));
    });

    let frames = left.len();
    let peak = left.iter().chain(&right);
    let peak = peak.fold(0.0_f32, |peak, sample| peak.max(sample.abs()));

    let audio = SampleFrames::new(rate, left.into(), Some(right.into()));
    let audio = audio.ok_or(Unrendered::Empty)?;
    disk.save_wav(out, &audio).map_err(Unrendered::Unwritten)?;
    Ok(Rendered {
        frames,
        rate,
        peak,
        lost: played.lost,
    })
}

#[cfg(test)]
mod tests;
