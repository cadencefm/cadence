use super::*;
use cadence_sound::instrument::Instrument;
use cadence_testkit::{bar_of, sampled, tone};
use std::path::PathBuf;
use tempfile::TempDir;

/// One bar of four beats at 128 BPM, at the rate the tests render at.
const BAR_FRAMES: usize = 90_000;
const RATE: u32 = 48_000;

/// A folder with a song kept in it, and where its render goes.
struct Kept {
    _folder: TempDir,
    disk: Disk,
    song: PathBuf,
    out: PathBuf,
}

fn kept(instrument: Instrument) -> Kept {
    let folder = TempDir::new().unwrap();
    let song = folder.path().join("song.json");
    let out = folder.path().join("song.wav");
    let disk = Disk::default();
    assert_eq!(disk.save(&song, &bar_of(instrument)), Ok(()));
    Kept {
        _folder: folder,
        disk,
        song,
        out,
    }
}

impl Kept {
    fn render(&self) -> Result<Rendered, Unrendered> {
        render(&self.disk, &self.song, &self.out, RATE)
    }

    /// The channels of the WAV the render wrote.
    fn written(&self) -> (Vec<f32>, Vec<f32>) {
        let wav = self.disk.sample(None, self.out.to_str().unwrap()).unwrap();
        assert_eq!(wav.audio().sample_rate(), RATE);
        let right = wav.audio().right().expect("a render is in stereo");
        (wav.audio().left().to_vec(), right.to_vec())
    }
}

/// The loudest sample of some frames.
fn loudest(frames: &[f32]) -> f32 {
    frames.iter().fold(0.0, |peak, frame| peak.max(frame.abs()))
}

#[test]
fn a_song_is_rendered_whole_to_a_wav_of_what_was_played() {
    let kept = kept(Instrument::demo_bass());
    let rendered = kept.render().unwrap();
    assert_eq!(
        (rendered.frames, rendered.rate, rendered.lost),
        (BAR_FRAMES, RATE, 0)
    );
    assert!(rendered.peak > 0.01, "{rendered:?}");

    let (left, right) = kept.written();
    assert_eq!((left.len(), right.len()), (BAR_FRAMES, BAR_FRAMES));
    let written = loudest(&left).max(loudest(&right));
    assert!(
        (written - rendered.peak).abs() < 0.001,
        "{written} {rendered:?}"
    );
    // A note is held to the end of the bar, and the file stops with it sounding.
    assert!(loudest(&left[BAR_FRAMES - 480..]) > 0.01);
}

#[test]
fn a_sampler_plays_the_file_it_names() {
    let kept = kept(sampled(&["hit.wav"]));
    let hit = kept.song.with_file_name("hit.wav");
    assert_eq!(kept.disk.save_wav(&hit, &tone(2 * BAR_FRAMES)), Ok(()));

    let rendered = kept.render().unwrap();
    let (left, _) = kept.written();
    // The first beat, in which one note of it sounds alone; the file holds it to the
    // nearest of its sixteen bits.
    let first = loudest(&left[..BAR_FRAMES / 4]);
    assert!(
        first > 0.05 && rendered.peak > first - 0.001,
        "{first} {rendered:?}"
    );
}

#[test]
fn a_song_that_names_what_is_not_read_is_not_rendered_and_nothing_is_written() {
    let kept = kept(sampled(&["gone.wav"]));
    let Err(Unrendered::Names(unread)) = kept.render() else {
        panic!("the song names a file that is not there");
    };
    let missing = |unread: &Unread| {
        let Unread::Sample { why, .. } = unread else {
            return false;
        };
        *why == StoreError::Missing
    };
    assert!(unread.len() == 1 && missing(&unread[0]), "{unread:?}");
    assert!(!kept.out.exists());
}

#[test]
fn a_rate_no_wav_is_written_at_and_a_song_that_is_not_kept_are_refused() {
    let kept = kept(Instrument::demo_bass());
    let at = |rate| render(&kept.disk, &kept.song, &kept.out, rate);
    assert_eq!(at(1), Err(Unrendered::Rate(1)));
    assert_eq!(at(1_000_000), Err(Unrendered::Rate(1_000_000)));
    let nowhere = kept.song.with_file_name("other.json");
    let rendered = render(&kept.disk, &nowhere, &kept.out, RATE);
    assert_eq!(rendered, Err(Unrendered::Song(StoreError::Missing)));
    assert!(!kept.out.exists());
}

#[test]
fn a_render_is_said_in_a_line_with_what_of_it_is_not_as_written() {
    let rendered = Rendered {
        frames: BAR_FRAMES,
        rate: RATE,
        peak: 0.5,
        lost: 0,
    };
    assert_eq!(
        rendered.to_string(),
        "90000 frames, 1.88 s at 48000 Hz, peak -6.0 dBFS"
    );
    let over = Rendered {
        peak: 2.0,
        lost: 3,
        ..rendered
    };
    assert_eq!(
        over.to_string(),
        "90000 frames, 1.88 s at 48000 Hz, peak +6.0 dBFS, held to full scale, 3 notes not played"
    );
}
