//! A sample as a rack plays it: decoded audio, the slices marked in it, and what its file
//! says about playing it.

use crate::instrument::{KeyRange, MidiVelocities};
use cadence_dsp::finite::sanitize_clamp;
use cadence_dsp::peaks::compute_waveform_peaks_window;
use cadence_dsp::sampler_voice::{played_loop, SampleFrames, SampleLoopMode, MIN_LOOP_FRAMES};
use cadence_dsp::slice::MAX_SAMPLE_SLICES;
use cadence_id::{ModuleId, RackId, ZoneId};
use cadence_notation::name::Name;
use cadence_notation::note::MidiNote;
use std::ops::{Deref, Range};
use std::sync::Arc;

/// Which sampler: the module, in its zone, in its rack. A sample bank finds a loaded
/// sample by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModuleSampleKey {
    pub rack: RackId,
    pub zone: ZoneId,
    pub module: ModuleId,
}

/// The most characters a slice's label has.
pub const MAX_SLICE_LABEL_CHARS: usize = 48;

/// What a slice of a sample is called.
pub type SliceLabel = Name<MAX_SLICE_LABEL_CHARS>;

/// One slice of a sample: the frame it starts at, and the label its file gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleSlice {
    pub frame: usize,
    pub label: Option<SliceLabel>,
}

/// The slices marked in a sample: in order of frame, no two at one frame, and no more
/// than a sample may have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slices(Vec<SampleSlice>);

impl Slices {
    /// No slices.
    pub(crate) const NONE: Self = Self(Vec::new());
}

impl Default for Slices {
    fn default() -> Self {
        Self::NONE
    }
}

impl FromIterator<SampleSlice> for Slices {
    /// Of two slices at one frame the first given is kept, and takes the other's label
    /// when it has none. Of more than a sample may have, the earliest are kept.
    fn from_iter<I: IntoIterator<Item = SampleSlice>>(slices: I) -> Self {
        let mut slices: Vec<SampleSlice> = slices.into_iter().collect();
        slices.sort_by_key(|slice| slice.frame);
        let mut kept: Vec<SampleSlice> = Vec::with_capacity(slices.len().min(MAX_SAMPLE_SLICES));
        for slice in slices {
            let full = kept.len() == MAX_SAMPLE_SLICES;
            match kept.last_mut().filter(|last| last.frame == slice.frame) {
                Some(last) if last.label.is_none() => last.label = slice.label,
                Some(_) => {}
                None if full => break,
                None => kept.push(slice),
            }
        }
        Self(kept)
    }
}

impl Deref for Slices {
    type Target = [SampleSlice];

    fn deref(&self) -> &[SampleSlice] {
        &self.0
    }
}

impl Slices {
    /// Those that start inside a sample of so many frames.
    pub fn within(mut self, frames: usize) -> Self {
        self.0.retain(|slice| slice.frame < frames);
        self
    }

    /// The slices that start inside a stretch of the sample, each running to the next
    /// or to the end of the stretch. A stretch with no slice in it has none: editing it
    /// never makes one at its start.
    pub fn markers(&self, frames: Range<usize>) -> impl Iterator<Item = SliceMarker<'_>> + Clone {
        let slices = self.0.as_slice();
        slices
            .iter()
            .enumerate()
            .filter_map(move |(index, marker)| {
                if !frames.contains(&marker.frame) {
                    return None;
                }
                let next = slices.get(index + 1);
                let end = next.map_or(frames.end, |next| next.frame.min(frames.end));
                (end > marker.frame).then_some(SliceMarker {
                    index,
                    start_frame: marker.frame,
                    end_frame: end,
                    label: marker.label.as_ref().map(SliceLabel::as_str),
                })
            })
    }

    /// What a stretch of the sample plays as: each of its slices, or all of it as one
    /// when it has none.
    pub fn regions(&self, frames: Range<usize>) -> Vec<(usize, usize, Option<&str>)> {
        let mut regions: Vec<_> = self
            .markers(frames.clone())
            .map(|marker| (marker.start_frame, marker.end_frame, marker.label))
            .collect();
        if regions.is_empty() && !frames.is_empty() {
            regions.push((frames.start, frames.end, None));
        }
        regions
    }
}

/// A slice where a stretch of its sample shows it: where it plays, and which of the
/// sample's slices it is. Cropping a sample changes how its slices are numbered on
/// screen and leaves `index` as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliceMarker<'a> {
    pub index: usize,
    pub start_frame: usize,
    pub end_frame: usize,
    pub label: Option<&'a str>,
}

/// A stretch of a sample that repeats while a note is held: it holds at least
/// [`Loop::MIN_FRAMES`] frames and goes round one way or the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loop {
    mode: SampleLoopMode,
    start: usize,
    end: usize,
}

impl Loop {
    /// The fewest frames a loop holds, as a sampler voice plays one: a voice plays a
    /// stretch with room for fewer through once. A loop this short plays its frames in
    /// turn, as [`MIN_LOOP_FRAMES`] tells: a crossfade never leaves fewer repeating, a
    /// forward loop of N frames with a crossfade of X repeating every N - X of them.
    pub const MIN_FRAMES: usize = MIN_LOOP_FRAMES;

    /// The loop from `start` up to `end`. Refused when it would hold fewer than
    /// [`Self::MIN_FRAMES`] frames, or when `mode` is not to loop.
    pub fn new(mode: SampleLoopMode, start: usize, end: usize) -> Option<Self> {
        let long = end
            .checked_sub(start)
            .is_some_and(|frames| frames >= Self::MIN_FRAMES);
        (mode != SampleLoopMode::Off && long).then_some(Self { mode, start, end })
    }

    /// Forwards, or forwards and back. Never off.
    pub fn mode(self) -> SampleLoopMode {
        self.mode
    }

    pub fn start(self) -> usize {
        self.start
    }

    /// The frame after its last.
    pub fn end(self) -> usize {
        self.end
    }

    /// This loop kept to a sample of so many frames, as a voice plays it on the whole
    /// sample ([`played_loop`]): one that runs past the end stops there, and one that
    /// starts too near the end to hold a loop's fewest frames starts that many before it.
    /// None of a sample shorter than a loop may be.
    pub fn within(self, frames: usize) -> Option<Self> {
        let (start, end) = played_loop(0, frames, self.start, self.end)?;
        Self::new(self.mode, start, end)
    }
}

/// Where a sample's pitch is, as its file states it: the key nearest the pitch, and how
/// far off that key it is in cents, more than half a semitone below it and up to half a
/// semitone above it, as 32 bits hold it. So each pitch has one form. The lowest key is
/// the one exception: a pitch half a semitone below it is that key and -50 cents, as no
/// key is beneath it. A file may give the cents and no key.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tuning {
    key: Option<MidiNote>,
    cents: f32,
}

impl Tuning {
    /// The most cents a tuning is off its key: half a semitone.
    pub const MOST_CENTS: f32 = 50.0;

    /// A pitch `cents` off `key`, as the key nearest it and what is left over. A pitch
    /// halfway between two keys is the lower key and half a semitone above it. One past
    /// the highest key or below the lowest is the key at that end and half a semitone off
    /// it at most, and with no key the cents are kept to half a semitone either way.
    /// Cents that are no number are none, and cents with no end are as far as there is.
    ///
    /// The cents are narrowed once to the 32 bits a tuning holds, after whole semitones
    /// are taken off them in 64, which is exact, so what is left is held as finely as
    /// 32 bits hold what is near nothing. The key and what is left are then chosen on
    /// the cents as they are held, so nothing rounds afterwards.
    pub fn nearest(key: Option<MidiNote>, cents: impl Into<f64>) -> Self {
        let cents = cents.into();
        let most = Self::MOST_CENTS;
        let Some(key) = key else {
            return Self {
                key: None,
                cents: sanitize_clamp(cents as f32, -most, most, 0.0),
            };
        };
        let (from, top) = (f64::from(key.get()), f64::from(MidiNote::HIGHEST.get()));
        let reach = f64::from(most);
        let cents = sanitize_clamp(
            cents,
            -from * 100.0 - reach,
            (top - from) * 100.0 + reach,
            0.0,
        );
        // How many keys up lies the one whose stretch, from half a semitone below it to
        // half above, holds the pitch, the bottom of the stretch left to the key beneath.
        let whole = ((cents - reach) / 100.0).ceil().clamp(-from, top - from);
        let (mut nearest, mut left) = (from + whole, (cents - whole * 100.0) as f32);
        // Narrowed to half a semitone below a key, the pitch is the bottom of that key's
        // stretch, which is the key beneath's: but at the lowest key, which has none.
        if left <= -most && nearest > 0.0 {
            (nearest, left) = (nearest - 1.0, left + 100.0);
        }
        Self {
            key: MidiNote::new(nearest as u8),
            cents: left,
        }
    }

    /// The key nearest the pitch, when the file gives one.
    pub fn key(self) -> Option<MidiNote> {
        self.key
    }

    /// How far off its key the pitch is, in cents.
    pub fn cents(self) -> f32 {
        self.cents
    }
}

/// What a sample's file says about playing it. A file may say none of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleMetadata {
    /// The key it was recorded at, and how far off that key it is.
    pub tuning: Tuning,
    /// The keys it plays on.
    pub keys: Option<KeyRange>,
    /// The velocities it answers to.
    pub velocities: Option<MidiVelocities>,
    /// The stretch of it that repeats while a note is held.
    pub looped: Option<Loop>,
    pub slices: Slices,
}

impl SampleMetadata {
    /// This, kept to a sample of so many frames: its loop and its slices are inside it.
    pub fn within(self, frames: usize) -> Self {
        Self {
            looped: self.looped.and_then(|looped| looped.within(frames)),
            slices: self.slices.within(frames),
            ..self
        }
    }
}

/// Why the bytes of a file were not decoded as a sample.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undecoded {
    /// It is empty.
    Empty,
    /// It is not a kind of audio file that is read.
    Unrecognised(Cause),
    /// It holds no audio to decode.
    NoAudio,
    /// Its audio is in a form that is not decoded.
    Unsupported(Cause),
    /// Its audio could not be read through.
    Corrupt(Cause),
    /// It ends before the first block of its audio does.
    Truncated,
    /// Its audio changes sample rate or channels part-way.
    Uneven,
    /// It decodes to more audio than a sample may hold.
    TooLong,
    /// It is at this sample rate, which is outside what a sample may be at.
    Rate(u32),
    /// It says it has this many channels, which is outside what a sample's file may have.
    Channels(u16),
    /// It decodes to no frames.
    NoFrames,
}

/// What the decoder underneath said of the bytes it could not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cause(Box<str>);

impl Cause {
    pub fn new(said: &str) -> Self {
        Self(said.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A decoded sample: its audio, an outline of it to draw, and what its file says about
/// playing it, kept to the audio there is. It has at least one frame.
#[derive(Debug)]
pub struct SampleData {
    audio: SampleFrames,
    peaks: Box<[(f32, f32)]>,
    stated: SampleMetadata,
}

impl SampleData {
    /// The most points the outline of a sample has. A sample of fewer frames has a
    /// point for each.
    pub const PEAKS: usize = 512;

    /// The sample of some audio and what its file states. None when the audio has no
    /// frames.
    pub fn new(audio: SampleFrames, stated: SampleMetadata) -> Option<Self> {
        let frames = audio.frames();
        if frames == 0 {
            return None;
        }
        let (left, right) = (audio.left(), audio.right());
        let peaks = compute_waveform_peaks_window(left, right, 0, frames, Self::PEAKS);
        Some(Self {
            peaks: peaks.into_boxed_slice(),
            stated: stated.within(frames),
            audio,
        })
    }

    pub fn audio(&self) -> &SampleFrames {
        &self.audio
    }

    pub fn frames(&self) -> usize {
        self.audio.frames()
    }

    /// How far below and above silence the audio reaches, its channels taken as one, in
    /// each of up to [`Self::PEAKS`] stretches of it, first to last.
    pub fn peaks(&self) -> &[(f32, f32)] {
        &self.peaks
    }

    /// What the file says about playing it: its loop and its slices are inside the
    /// audio.
    pub fn stated(&self) -> &SampleMetadata {
        &self.stated
    }
}

/// A sample to hear by itself, apart from the song: all of it or a stretch of it, once
/// through, as its file says to pitch it.
#[derive(Clone, Debug)]
pub struct SamplePreview {
    sample: Arc<SampleData>,
    frames: Range<usize>,
}

impl SamplePreview {
    /// All of a sample.
    pub fn full(sample: Arc<SampleData>) -> Self {
        let frames = 0..sample.frames();
        Self { sample, frames }
    }

    /// A stretch of a sample, such as one slice of it: kept to the sample, and at least
    /// a frame long.
    pub fn region(sample: Arc<SampleData>, frames: Range<usize>) -> Self {
        let last = sample.frames() - 1;
        let start = frames.start.min(last);
        let end = frames.end.clamp(start + 1, last + 1);
        Self {
            sample,
            frames: start..end,
        }
    }

    pub fn sample(&self) -> &Arc<SampleData> {
        &self.sample
    }

    /// The frames of the sample that are heard.
    pub fn frames(&self) -> Range<usize> {
        self.frames.clone()
    }
}

/// Parse an embedded scientific pitch token (`C4`, `F#3`, `Db5`, `A#2ogg`, `C-1`, etc.)
/// from a sample filename or label without false positives on words (`Cello`, `Brass`)
/// or bare track/index numbers (`(1)`, `Take_2`, `A440`).
pub fn parse_filename_midi(name: &str) -> Option<u8> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    if base.is_empty() {
        return None;
    }
    let stem = strip_audio_ext_dot(base);
    let chunks: Vec<&str> = stem
        .split([' ', '_', '.', '(', ')', '[', ']'])
        .filter(|s| !s.is_empty())
        .collect();
    for &chunk in chunks.iter().rev() {
        if let Some(midi) = parse_note_chunk(chunk) {
            return Some(midi);
        }
    }
    None
}

fn parse_note_chunk(chunk: &str) -> Option<u8> {
    if let Some(m) = parse_exact_note_token(chunk) {
        return Some(m);
    }
    let parts: Vec<&str> = chunk.split('-').collect();
    if parts.len() <= 1 {
        return None;
    }
    let mut i = parts.len();
    while i > 0 {
        i -= 1;
        // Handle negative octave `-1` (e.g. `Bass-C-1` or `C#-1`).
        if parts[i] == "1" && i > 0 {
            let combined = format!("{}-1", parts[i - 1]);
            if let Some(m) = parse_exact_note_token(&combined) {
                return Some(m);
            }
        }
        if let Some(m) = parse_exact_note_token(parts[i]) {
            return Some(m);
        }
    }
    None
}

fn strip_audio_ext_dot(name: &str) -> &str {
    if let Some((stem, ext)) = name.rsplit_once('.') {
        if !stem.is_empty()
            && SUPPORTED_SAMPLE_EXTENSIONS
                .iter()
                .any(|s| ext.eq_ignore_ascii_case(s))
        {
            return stem;
        }
    }
    name
}

/// Authoritative list of supported audio sample file extensions (ordered longest-first so
/// suffix stripping matches `"aiff"` before `"aif"`).
pub const SUPPORTED_SAMPLE_EXTENSIONS: &[&str] =
    &["aiff", "flac", "wav", "ogg", "mp3", "aif", "wv"];

fn parse_exact_note_token(raw: &str) -> Option<u8> {
    let tok = strip_glued_audio_suffix(raw.trim());
    MidiNote::parse(tok).map(MidiNote::get)
}

fn strip_glued_audio_suffix(tok: &str) -> &str {
    let lower = tok.to_ascii_lowercase();
    for &suffix in SUPPORTED_SAMPLE_EXTENSIONS {
        if lower.ends_with(suffix) && tok.len() > suffix.len() {
            let prefix = &tok[..tok.len() - suffix.len()];
            if prefix.chars().last().is_some_and(|c| c.is_ascii_digit()) {
                return prefix;
            }
        }
    }
    tok
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_dsp::slice::detect_grid_slices;

    fn plain(frame: usize) -> SampleSlice {
        SampleSlice { frame, label: None }
    }

    #[test]
    fn a_sample_key_tells_racks_zones_and_modules_apart() {
        let key = |rack: u64, zone: ZoneId, module: ModuleId| ModuleSampleKey {
            rack: RackId::new(rack).unwrap(),
            zone,
            module,
        };
        let (first, second) = (ModuleId::FIRST, ModuleId::FIRST.next().unwrap());
        let here = key(1, ZoneId::FIRST, first);
        for elsewhere in [
            key(1, ZoneId::FIRST, second),
            key(1, ZoneId::FIRST.next().unwrap(), first),
            key(2, ZoneId::FIRST, first),
            key((1 << 31) + 1, ZoneId::FIRST, first),
        ] {
            assert_ne!(here, elsewhere);
        }
    }

    #[test]
    fn cropped_markers_keep_their_source_indices_and_unmarked_audio_still_plays() {
        let markers: Slices = [0, 100, 200, 300].map(plain).into_iter().collect();
        let visible: Vec<_> = markers
            .markers(100..300)
            .map(|m| (m.index, m.start_frame, m.end_frame))
            .collect();
        assert_eq!(visible, [(1, 100, 200), (2, 200, 300)]);
        assert_eq!(markers.markers(4..99).count(), 0);
        assert_eq!(markers.regions(4..99), [(4, 99, None)]);
        assert!(markers.regions(100..100).is_empty());
    }

    #[test]
    fn slices_are_in_order_one_to_a_frame_and_no_more_than_a_sample_may_have() {
        let named = |frame, label: &str| SampleSlice {
            frame,
            label: SliceLabel::salvaged(label),
        };
        let given = [named(300, "First"), plain(100), named(100, "Second")];
        let slices: Slices = given.into_iter().chain([named(300, "Other")]).collect();
        // The first at a frame stays, and takes a label only when it has none.
        assert_eq!(&*slices, [named(100, "Second"), named(300, "First")]);
        assert_eq!(&*slices.clone().within(300), [named(100, "Second")]);
        assert!(slices.within(0).is_empty());
        let many: Slices = (0..MAX_SAMPLE_SLICES + 9).rev().map(plain).collect();
        let last = many.last().map(|slice| slice.frame);
        assert_eq!(
            (many.len(), last),
            (MAX_SAMPLE_SLICES, Some(MAX_SAMPLE_SLICES - 1))
        );
    }

    #[test]
    fn a_loop_holds_two_frames_and_stays_inside_its_sample() {
        let forward = SampleLoopMode::Forward;
        assert_eq!(Loop::new(SampleLoopMode::Off, 0, 10), None);
        assert_eq!(Loop::new(forward, 10, 10), None);
        assert_eq!(Loop::new(forward, 10, 11), None);
        assert_eq!(Loop::new(forward, 20, 10), None);
        let ends = |looped: Option<Loop>| looped.map(|looped| (looped.start(), looped.end()));
        assert_eq!(ends(Loop::new(forward, 10, 12)), Some((10, 12)));
        let looped = Loop::new(SampleLoopMode::PingPong, 100, 900).unwrap();
        assert_eq!(ends(looped.within(1_000)), Some((100, 900)));
        assert_eq!(ends(looped.within(500)), Some((100, 500)));
        assert_eq!(ends(looped.within(50)), Some((48, 50)));
        assert_eq!(ends(looped.within(2)), Some((0, 2)));
        assert_eq!(ends(looped.within(1)), None);
        assert_eq!(ends(looped.within(0)), None);
        assert_eq!(
            looped.within(50).map(Loop::mode),
            Some(SampleLoopMode::PingPong)
        );
        // A loop kept to a sample is the one a voice plays on the whole of it.
        for (start, end) in [(0, 2), (5, 9), (100, 900), (998, 1_000)] {
            let looped = Loop::new(forward, start, end).unwrap();
            for frames in [0, 1, 2, 3, 4, 8, 9, 10, 500, 999, 1_000, 2_000] {
                assert_eq!(
                    ends(looped.within(frames)),
                    played_loop(0, frames, start, end),
                    "{start}..{end} of {frames}"
                );
            }
        }
        // What a loop is kept to is a loop.
        for frames in 0..1_000 {
            let kept = looped.within(frames);
            assert_eq!(kept, kept.and_then(|kept| kept.within(frames)), "{frames}");
            assert!(kept.is_none_or(|kept| kept.end() - kept.start() >= Loop::MIN_FRAMES));
        }
    }

    #[test]
    fn a_tuning_is_the_key_nearest_its_pitch_and_no_more_than_half_a_semitone_off_it() {
        let tuned = |key: u8, cents: f32| {
            let tuning = Tuning::nearest(MidiNote::new(key), cents);
            (tuning.key().map(MidiNote::get), tuning.cents())
        };
        assert_eq!(tuned(60, 75.0), (Some(61), -25.0));
        assert_eq!(tuned(60, -75.0), (Some(59), 25.0));
        assert_eq!(tuned(60, 150.0), (Some(61), 50.0));
        assert_eq!(tuned(60, -250.5), (Some(57), 49.5));
        assert_eq!(tuned(60, 12.345), (Some(60), 12.345));
        // Halfway between two keys is the lower key and half a semitone above it.
        assert_eq!(
            [tuned(60, 50.0), tuned(60, -50.0)],
            [(Some(60), 50.0), (Some(59), 50.0)]
        );
        assert_eq!(tuned(60, -49.99), (Some(60), -49.99));
        // Nothing is past either end, and the lowest key alone is half a semitone above
        // what is beneath it.
        assert_eq!(
            [tuned(127, 75.0), tuned(0, -75.0)],
            [(Some(127), 50.0), (Some(0), -50.0)]
        );
        assert_eq!(tuned(0, -50.0), (Some(0), -50.0));
        // What is not a number is no tuning, and one with no end is the furthest there is.
        assert_eq!(
            [
                tuned(60, f32::NAN),
                tuned(60, f32::INFINITY),
                tuned(60, f32::NEG_INFINITY)
            ],
            [(Some(60), 0.0), (Some(127), 50.0), (Some(0), -50.0)]
        );
        // With no key, the cents stay within half a semitone.
        let unkeyed = |cents: f32| Tuning::nearest(None, cents).cents();
        assert_eq!(
            [unkeyed(12.5), unkeyed(80.0), unkeyed(-80.0)],
            [12.5, 50.0, -50.0]
        );
        assert_eq!(
            [
                unkeyed(f32::NAN),
                unkeyed(f32::INFINITY),
                unkeyed(f32::NEG_INFINITY)
            ],
            [0.0, 50.0, -50.0]
        );
        // Every pitch has one form, and a form is the pitch it says.
        for key in [0, 1, 64, 126, 127] {
            for cents in (-4_000..=4_000).map(|tenths| tenths as f32 / 10.0) {
                let tuning = Tuning::nearest(MidiNote::new(key), cents);
                let off = tuning.cents();
                let lowest = tuning.key() == MidiNote::new(0);
                assert!(off <= Tuning::MOST_CENTS, "{key} {cents}");
                assert!(
                    off > -Tuning::MOST_CENTS || lowest && off == -50.0,
                    "{key} {cents}"
                );
                assert_eq!(Tuning::nearest(tuning.key(), off), tuning, "{key} {cents}");
                let pitch = |tuning: Tuning| {
                    let key = tuning.key().map_or(0.0, |key| f64::from(key.get()));
                    key * 100.0 + f64::from(tuning.cents())
                };
                let asked = f64::from(key) * 100.0 + f64::from(cents);
                if (-50.0..=12_750.0).contains(&asked) {
                    assert!((pitch(tuning) - asked).abs() < 1e-3, "{key} {cents}");
                }
            }
        }
        // What is finer than a millionth of a cent is kept, given finely enough.
        let fine = Tuning::nearest(MidiNote::new(60), 100.0 - 1e-7_f64);
        assert_eq!(fine.key(), MidiNote::new(61));
        assert!((f64::from(fine.cents()) + 1e-7).abs() < 1e-12, "{fine:?}");
        assert_eq!(Tuning::default(), Tuning::nearest(None, 0.0));
    }

    #[test]
    fn a_tuning_has_one_form_however_near_the_end_of_a_stretch_its_pitch_is() {
        // The 32-bit neighbours of each end of the stretches about a key, and 64-bit
        // amounts a hair off each end.
        let mut near = Vec::new();
        for end in [-250.0_f32, -150.0, -50.0, 50.0, 150.0, 250.0] {
            for step in -64_i32..=64 {
                let bits = end.to_bits().wrapping_add_signed(step);
                near.push(f64::from(f32::from_bits(bits)));
            }
            for hair in [1e-15, 1e-12, 1e-9, 1e-7, 1e-6, 1e-4] {
                near.extend([f64::from(end) - hair, f64::from(end) + hair]);
            }
        }
        for key in 0..=MidiNote::HIGHEST.get() {
            for &cents in &near {
                let tuning = Tuning::nearest(MidiNote::new(key), cents);
                let off = tuning.cents();
                let lowest = tuning.key() == MidiNote::new(0);
                let floor = if lowest { off >= -50.0 } else { off > -50.0 };
                assert!(floor && off <= 50.0, "{key} {cents}: {tuning:?}");
                assert_eq!(Tuning::nearest(tuning.key(), off), tuning, "{key} {cents}");
            }
        }
        // Half a semitone and a hair above a key is held as half a semitone above it.
        let hair = Tuning::nearest(MidiNote::new(60), 50.0 + 1e-9);
        assert_eq!((hair.key(), hair.cents()), (MidiNote::new(60), 50.0));
        let hair = Tuning::nearest(MidiNote::new(61), -50.0 + 1e-9);
        assert_eq!((hair.key(), hair.cents()), (MidiNote::new(60), 50.0));
    }

    #[test]
    fn a_decoded_sample_has_a_frame_and_holds_what_its_file_states_inside_it() {
        let audio = |frames: usize| {
            let left = vec![0.5; frames].into_boxed_slice();
            SampleFrames::new(48_000, left, None).unwrap()
        };
        assert!(SampleData::new(audio(0), SampleMetadata::default()).is_none());
        let stated = SampleMetadata {
            looped: Loop::new(SampleLoopMode::Forward, 10, 5_000),
            slices: [0, 50, 100, 400].map(plain).into_iter().collect(),
            ..SampleMetadata::default()
        };
        let sample = SampleData::new(audio(100), stated).unwrap();
        let looped = sample.stated().looped.unwrap();
        assert_eq!((looped.start(), looped.end()), (10, 100));
        assert_eq!(sample.stated().slices.len(), 2);
        assert_eq!((sample.frames(), sample.peaks().len()), (100, 100));
        assert!(sample.peaks().iter().all(|peak| *peak == (0.0, 0.5)));

        // A stretch to hear is inside the sample and at least a frame long.
        let sample = Arc::new(sample);
        assert_eq!(SamplePreview::full(Arc::clone(&sample)).frames(), 0..100);
        let heard = |start, end| SamplePreview::region(Arc::clone(&sample), start..end).frames();
        assert_eq!(heard(20, 40), 20..40);
        assert_eq!(heard(90, 500), 90..100);
        assert_eq!(heard(300, 200), 99..100);
    }
    #[test]
    fn grid_slicer_and_slice_regions_partition_window_cleanly() {
        let sr = 48_000;
        let audio: Vec<f32> = (0..4_800)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let grid = detect_grid_slices(0, 4_800, 4, &audio, None, sr, true);
        assert_eq!(grid.len(), 4);
        assert_eq!(grid[0], 0);
        // Interior grid boundaries snapped near zero crossings (~1200, ~2400, ~3600).
        for &f in &grid[1..] {
            assert!(
                audio[f].abs() < 0.08,
                "grid slice {f} not near zero: {}",
                audio[f]
            );
        }

        let slices: Slices = grid
            .iter()
            .enumerate()
            .map(|(i, &frame)| SampleSlice {
                frame,
                label: SliceLabel::salvaged(&format!("Hit {}", i + 1)),
            })
            .collect();
        let regions = slices.regions(0..4_800);
        assert_eq!(regions.len(), 4);
        assert_eq!(regions[0].0, 0);
        assert_eq!(regions[3].1, 4_800);
        assert_eq!(regions[0].2, Some("Hit 1"));
    }
}
