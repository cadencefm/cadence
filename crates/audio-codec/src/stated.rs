//! What a RIFF WAVE file states about its sample, read from its chunks and written as
//! chunks: the key it was recorded at and how far off it (`smpl`, `inst`), the keys and
//! velocities it plays on (`inst`), its loop (`smpl`), and its slices (`cue `, with their
//! labels in `LIST`/`adtl`).

use crate::riff::{self, le_u32, Chunk, Chunks};
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_notation::note::MidiNote;
use cadence_sound::instrument::{KeyRange, MidiVelocities};
use cadence_sound::sample::{FineTune, Loop, SampleMetadata, SampleSlice, SliceLabel};
use std::collections::HashMap;

/// The most cue points read from one chunk.
const MOST_CUES: usize = 4_096;

/// A semitone as `smpl` counts it: how far above its key a sample is, is a part of this.
const SEMITONE: f64 = 4_294_967_296.0;

/// The key `smpl` and `inst` give for a sample that states none.
const NO_KEY: u8 = 0xFF;

/// What `inst` says of the key a sample was recorded at. Either may be there without
/// the other.
#[derive(Clone, Copy, Default)]
struct Instrument {
    root: Option<u8>,
    fine: Option<i8>,
}

/// What a file's chunks state about its sample.
///
/// A range of every key, or of every velocity, states nothing: `inst` has no way to
/// leave either out, so a file that gives its key gives them too.
pub(crate) fn read<'a>(chunks: impl Iterator<Item = Chunk<'a>>) -> SampleMetadata {
    let mut stated = SampleMetadata::default();
    let mut unity: Option<(u8, u32)> = None;
    let mut instrument = Instrument::default();
    let mut cues: Vec<(u32, usize)> = Vec::new();
    let mut labels: HashMap<u32, SliceLabel> = HashMap::new();
    for chunk in chunks {
        let body = chunk.body;
        match &chunk.id {
            b"smpl" if body.len() >= 36 => {
                let key = le_u32(body, 12).and_then(|key| u8::try_from(key).ok());
                if let Some(key) = key.filter(|key| *key <= MidiNote::HIGHEST.get()) {
                    unity = le_u32(body, 16).map(|above| (key, above));
                }
                if let Some(looped) = first_loop(body) {
                    stated.looped = Some(looped);
                }
            }
            b"inst" if body.len() >= 2 => {
                let (key, fine) = (body[0], body[1] as i8);
                let keyed = key <= MidiNote::HIGHEST.get();
                if keyed {
                    instrument.root = Some(key);
                }
                if keyed || fine != 0 {
                    instrument.fine = Some(fine);
                }
                if let Some(&[low, high, soft, hard]) = body.get(3..7).and_then(<[u8]>::first_chunk)
                {
                    let root = instrument.root.unwrap_or(MidiNote::MIDDLE_C.get());
                    // Nothing but the bottom key, for a sample recorded elsewhere, is a
                    // chunk left at zero.
                    let unset = low == 0 && high == 0 && root > 0;
                    if let Some(keys) = KeyRange::new(low, high).filter(|_| !unset) {
                        stated.keys = Some(keys).filter(|keys| *keys != KeyRange::ALL);
                    }
                    if let Some(velocities) = MidiVelocities::new(soft, hard) {
                        let all = (velocities.low(), velocities.high()) == (0, 127);
                        stated.velocities = (!all).then_some(velocities);
                    }
                }
            }
            b"cue " if body.len() >= 4 => {
                let declared = le_u32(body, 0).unwrap_or(0) as usize;
                let fit = (body.len() - 4) / 24;
                for cue in 0..declared.min(fit).min(MOST_CUES) {
                    let at = 4 + cue * 24;
                    let read = (
                        le_u32(body, at),
                        le_u32(body, at + 4),
                        le_u32(body, at + 20),
                    );
                    if let (Some(id), Some(position), Some(offset)) = read {
                        // Where it is in the data, or else where it is in the play order.
                        let frame = if offset > 0 || position == 0 {
                            offset
                        } else {
                            position
                        };
                        cues.push((id, frame as usize));
                    }
                }
            }
            b"LIST" if body.starts_with(b"adtl") => {
                for note in Chunks::after(body, 4) {
                    let Some(id) = le_u32(note.body, 0).filter(|_| &note.id == b"labl") else {
                        continue;
                    };
                    let text = &note.body[4..];
                    let text = text.split(|byte| *byte == 0).next().unwrap_or(text);
                    if let Some(label) = SliceLabel::salvaged(&String::from_utf8_lossy(text)) {
                        labels.entry(id).or_insert(label);
                    }
                }
            }
            _ => {}
        }
    }
    (stated.root, stated.fine) = tuning(unity, instrument);
    let slice = |(id, frame): (u32, usize)| SampleSlice {
        frame,
        label: labels.get(&id).cloned(),
    };
    stated.slices = cues.into_iter().map(slice).collect();
    stated
}

/// The first loop a `smpl` chunk gives, when it gives one that holds more than a frame.
fn first_loop(smpl: &[u8]) -> Option<Loop> {
    if le_u32(smpl, 28)? == 0 || smpl.len() < 60 {
        return None;
    }
    let mode = match le_u32(smpl, 40)? {
        1 => SampleLoopMode::PingPong,
        _ => SampleLoopMode::Forward,
    };
    // The chunk gives the last frame of the loop.
    let (start, last) = (le_u32(smpl, 44)? as usize, le_u32(smpl, 48)? as usize);
    Loop::new(mode, start, last.saturating_add(1)).filter(|_| last > start)
}

/// The key a sample was recorded at and how far off it, from what `smpl` and `inst` say.
///
/// `smpl` gives a key and how far above it the sample is, so a sample below its key is
/// given as above the key beneath. It is read back as the key it is nearest. When `smpl`
/// says the sample is on its key, `inst` may still say how far off it is, if it is the
/// same key that `inst` gives.
fn tuning(unity: Option<(u8, u32)>, instrument: Instrument) -> (Option<MidiNote>, FineTune) {
    let cents = |fine: Option<i8>| fine.map_or(FineTune::default(), |fine| tuned(f32::from(fine)));
    let Some((key, above)) = unity else {
        return (
            instrument.root.and_then(MidiNote::new),
            cents(instrument.fine),
        );
    };
    if above == 0 {
        let same = instrument.root.is_none_or(|root| root == key);
        return (MidiNote::new(key), cents(instrument.fine.filter(|_| same)));
    }
    let above = (f64::from(above) / SEMITONE * 100.0) as f32;
    // At half a semitone either key is as near, and `inst` may say which was meant.
    let halfway = above >= 49.999
        && instrument.root == Some(key.saturating_add(1))
        && instrument.fine.is_some_and(|fine| fine < 0);
    if (above > 50.0 || halfway) && key < MidiNote::HIGHEST.get() {
        (MidiNote::new(key + 1), tuned(above - 100.0))
    } else {
        (MidiNote::new(key), tuned(above))
    }
}

fn tuned(cents: f32) -> FineTune {
    FineTune::nearest(cents)
}

/// The chunks that state this of a sample at a sample rate. Nothing is written of what
/// is not stated, and a sample that states nothing has no chunks.
pub(crate) fn chunks(sample_rate: u32, stated: &SampleMetadata) -> Vec<u8> {
    let mut out = Vec::new();
    let root = stated.root.map(MidiNote::get);
    let fine = stated.fine.cents();

    let instrument = root.is_some() || fine != 0.0 || stated.keys.is_some();
    if instrument || stated.velocities.is_some() {
        let (key, cents) = nearest_key(root, fine);
        let keys = stated.keys.unwrap_or(KeyRange::ALL);
        let velocities = stated.velocities.map_or((0, 127), |v| (v.low(), v.high()));
        let body = [
            key.unwrap_or(NO_KEY),
            cents as u8,
            0,
            keys.low(),
            keys.high(),
            velocities.0,
            velocities.1,
        ];
        riff::write(&mut out, b"inst", &body);
    }

    if root.is_some() || stated.looped.is_some() {
        let mut body = vec![0u8; if stated.looped.is_some() { 60 } else { 36 }];
        let period = (1_000_000_000_u64 / u64::from(sample_rate.max(1))) as u32;
        let (key, above) = root.map_or((u32::MAX, 0), |root| unity(root, fine));
        body[8..12].copy_from_slice(&period.to_le_bytes());
        body[12..16].copy_from_slice(&key.to_le_bytes());
        body[16..20].copy_from_slice(&above.to_le_bytes());
        if let Some(looped) = stated.looped {
            let kind: u32 = match looped.mode() {
                SampleLoopMode::PingPong => 1,
                _ => 0,
            };
            body[28..32].copy_from_slice(&1_u32.to_le_bytes());
            body[40..44].copy_from_slice(&kind.to_le_bytes());
            body[44..48].copy_from_slice(&(looped.start() as u32).to_le_bytes());
            body[48..52].copy_from_slice(&((looped.end() - 1) as u32).to_le_bytes());
        }
        riff::write(&mut out, b"smpl", &body);
    }

    if !stated.slices.is_empty() {
        let mut cues = Vec::with_capacity(4 + stated.slices.len() * 24);
        let mut labels = b"adtl".to_vec();
        cues.extend_from_slice(&(stated.slices.len() as u32).to_le_bytes());
        for (id, slice) in (1_u32..).zip(stated.slices.iter()) {
            let frame = slice.frame.min(u32::MAX as usize) as u32;
            cues.extend_from_slice(&id.to_le_bytes());
            cues.extend_from_slice(&frame.to_le_bytes());
            cues.extend_from_slice(b"data");
            cues.extend_from_slice(&[0; 8]);
            cues.extend_from_slice(&frame.to_le_bytes());
            if let Some(label) = &slice.label {
                let mut text = id.to_le_bytes().to_vec();
                text.extend_from_slice(label.as_str().as_bytes());
                text.push(0);
                riff::write(&mut labels, b"labl", &text);
            }
        }
        riff::write(&mut out, b"cue ", &cues);
        if labels.len() > 4 {
            riff::write(&mut out, b"LIST", &labels);
        }
    }
    out
}

/// A key and how far off it, as `inst` gives them: the key it is nearest, and whole
/// cents no further than half a semitone either way. With no key there are only the
/// cents.
fn nearest_key(root: Option<u8>, fine: f32) -> (Option<u8>, i8) {
    let nearest = match root {
        Some(root) if fine > 50.0 && root < MidiNote::HIGHEST.get() => (root + 1, fine - 100.0),
        Some(root) if fine < -50.0 && root > 0 => (root - 1, fine + 100.0),
        _ => (root.unwrap_or(NO_KEY), fine),
    };
    let cents = nearest.1.round().clamp(-50.0, 50.0) as i8;
    (root.map(|_| nearest.0), cents)
}

/// A key and how far off it, as `smpl` gives them: a key and how far above it.
fn unity(root: u8, fine: f32) -> (u32, u32) {
    let top = MidiNote::HIGHEST.get();
    let (key, above) = if fine < 0.0 {
        match root.checked_sub(1) {
            Some(below) => (below, fine + 100.0),
            None => (0, 0.0),
        }
    } else if fine >= 100.0 {
        match root < top {
            true => (root + 1, 0.0),
            false => (top, 100.0),
        }
    } else {
        (root, fine)
    };
    let parts = (f64::from(above) / 100.0 * SEMITONE).round();
    match (parts >= SEMITONE, key < top) {
        (true, true) => (u32::from(key + 1), 0),
        (true, false) => (u32::from(key), u32::MAX),
        (false, _) => (u32::from(key), parts.max(0.0) as u32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{appended, has, tone};
    use crate::{decode, encode};

    fn slice(frame: usize, label: &str) -> SampleSlice {
        let label = SliceLabel::salvaged(label);
        SampleSlice { frame, label }
    }

    /// What a file with these chunks after its audio states.
    fn states(chunks: &[(&[u8; 4], &[u8])]) -> SampleMetadata {
        let mut wave = encode(&tone(1_200), &SampleMetadata::default()).unwrap();
        for (id, body) in chunks {
            wave = appended(wave, id, body);
        }
        decode(wave, None).unwrap().stated().clone()
    }

    /// A `smpl` chunk that gives a key and one loop.
    fn smpl(key: u32, kind: u32, start: u32, last: u32) -> Vec<u8> {
        let mut body = vec![0u8; 60];
        body[12..16].copy_from_slice(&key.to_le_bytes());
        body[28..32].copy_from_slice(&1_u32.to_le_bytes());
        body[40..44].copy_from_slice(&kind.to_le_bytes());
        body[44..48].copy_from_slice(&start.to_le_bytes());
        body[48..52].copy_from_slice(&last.to_le_bytes());
        body
    }

    /// What a sample states once written and read back.
    fn reread(stated: &SampleMetadata) -> SampleMetadata {
        let wave = encode(&tone(1_200), stated).unwrap();
        decode(wave, None).unwrap().stated().clone()
    }

    #[test]
    fn a_file_states_its_key_its_range_and_its_loop() {
        // Both chunks give a key: the one in `smpl` is taken.
        let inst = [60, 0, 0, 60, 72, 64, 127];
        let stated = states(&[(b"inst", &inst), (b"smpl", &smpl(64, 1, 100, 900))]);
        assert_eq!(stated.root, MidiNote::new(64));
        let looped = stated.looped.unwrap();
        let ends = (looped.mode(), looped.start(), looped.end());
        assert_eq!(ends, (SampleLoopMode::PingPong, 100, 901));
        assert_eq!(stated.keys, KeyRange::new(60, 72));
        assert_eq!(stated.velocities, MidiVelocities::new(64, 127));

        // `inst` alone gives a key and a tuning; velocities left at zero are none.
        let stated = states(&[(b"inst", &[55, (-15_i8) as u8, 0, 48, 60, 0, 0])]);
        assert_eq!(
            (stated.root, stated.fine.cents()),
            (MidiNote::new(55), -15.0)
        );
        assert_eq!(
            (stated.keys, stated.velocities),
            (KeyRange::new(48, 60), None)
        );

        // Keys and velocities out of order are none.
        let stated = states(&[(b"inst", &[60, 0, 0, 80, 50, 100, 20])]);
        assert_eq!((stated.keys, stated.velocities), (None, None));
        // A loop of one frame, or one that ends before it starts, is none.
        let unlooped = |start, last| states(&[(b"smpl", &smpl(60, 0, start, last))]).looped;
        assert_eq!((unlooped(500, 500), unlooped(500, 100)), (None, None));
        // A short `inst` gives a key and nothing else; a key past the top is none.
        assert_eq!(states(&[(b"inst", &[40, 0])]).root, MidiNote::new(40));
        assert_eq!(states(&[(b"inst", &[200, 0, 0, 10, 20, 1, 9])]).root, None);
    }

    #[test]
    fn every_key_and_every_velocity_state_nothing() {
        let stated = states(&[(b"inst", &[60, 0, 0, 0, 127, 0, 127])]);
        assert_eq!((stated.keys, stated.velocities), (None, None));
        // Nothing but the bottom key is a chunk left at zero, unless the sample is there.
        assert_eq!(states(&[(b"inst", &[60, 0, 0, 0, 0, 1, 127])]).keys, None);
        assert_eq!(
            states(&[(b"inst", &[0, 0, 0, 0, 0, 1, 127])]).keys,
            KeyRange::only(0)
        );
        // From the softest that sounds is not from silence, and is kept as given.
        let stated = states(&[(b"inst", &[60, 0, 0, 0, 127, 1, 127])]);
        assert_eq!(stated.velocities, MidiVelocities::new(1, 127));

        // So a sample that gives its key and nothing else says the same when read back.
        let keyed = SampleMetadata {
            root: MidiNote::new(36),
            ..SampleMetadata::default()
        };
        assert_eq!(reread(&keyed), keyed);
    }

    #[test]
    fn a_tuning_is_read_back_as_the_key_it_is_nearest() {
        for cents in [-50.0_f32, -25.0, -12.345, 0.0, 17.5, 49.0] {
            let stated = SampleMetadata {
                root: MidiNote::new(60),
                fine: FineTune::nearest(cents),
                keys: KeyRange::new(48, 72),
                looped: Loop::new(SampleLoopMode::Forward, 32, 400),
                ..SampleMetadata::default()
            };
            let read = reread(&stated);
            assert_eq!(read.root, MidiNote::new(60), "{cents}");
            assert!((read.fine.cents() - cents).abs() < 0.05, "{cents}");
        }
        // Past half a semitone above a key is nearer the key above.
        let sharp = SampleMetadata {
            root: MidiNote::new(60),
            fine: FineTune::nearest(50.5),
            ..SampleMetadata::default()
        };
        let read = reread(&sharp);
        assert_eq!((read.root, read.fine.cents()), (MidiNote::new(61), -49.5));
        // A whole semitone off a key is the next key, and the keys at either end have
        // none past them.
        let off = |root, cents| {
            let read = reread(&SampleMetadata {
                root: MidiNote::new(root),
                fine: FineTune::nearest(cents),
                ..SampleMetadata::default()
            });
            (read.root.map(MidiNote::get), read.fine.cents())
        };
        assert_eq!(
            [off(60, 100.0), off(60, -100.0)],
            [(Some(61), 0.0), (Some(59), 0.0)]
        );
        assert_eq!(
            [off(127, 100.0), off(0, -10.0)],
            [(Some(127), 100.0), (Some(0), -10.0)]
        );
    }

    #[test]
    fn both_chunks_give_the_key_a_sample_is_nearest() {
        let inst = |root: Option<u8>, cents: f32| {
            let stated = SampleMetadata {
                root: root.and_then(MidiNote::new),
                fine: FineTune::nearest(cents),
                ..SampleMetadata::default()
            };
            let wave = encode(&tone(64), &stated).unwrap();
            let chunk = riff::wave(&wave)
                .unwrap()
                .find(|chunk| &chunk.id == b"inst");
            chunk.map(|chunk| (chunk.body[0], chunk.body[1] as i8))
        };
        assert_eq!(inst(Some(60), -25.0), Some((60, -25)));
        assert_eq!(inst(Some(60), 50.0), Some((60, 50)));
        assert_eq!(inst(Some(60), 75.0), Some((61, -25)));
        assert_eq!(inst(Some(60), -75.0), Some((59, 25)));
        assert_eq!(inst(Some(60), 100.0), Some((61, 0)));
        // There is no key past either end, and no key to move from when none is given.
        assert_eq!(inst(Some(127), 75.0), Some((127, 50)));
        assert_eq!(inst(Some(0), -75.0), Some((0, -50)));
        assert_eq!(inst(None, 80.0), Some((NO_KEY, 50)));
        assert_eq!(inst(None, 0.0), None);

        // When `smpl` puts a sample on its key, what `inst` says of another key is not
        // about it.
        let other = states(&[(b"inst", &[72, 10, 0]), (b"smpl", &smpl(60, 0, 0, 0))]);
        assert_eq!((other.root, other.fine.cents()), (MidiNote::new(60), 0.0));
        let same = states(&[(b"inst", &[60, 10, 0]), (b"smpl", &smpl(60, 0, 0, 0))]);
        assert_eq!((same.root, same.fine.cents()), (MidiNote::new(60), 10.0));
    }

    #[test]
    fn what_is_not_stated_is_not_written() {
        let chunks = |stated: &SampleMetadata| {
            let wave = encode(&tone(512), stated).unwrap();
            [b"inst", b"smpl", b"cue ", b"LIST"].map(|id| has(&wave, id))
        };
        let nothing = SampleMetadata::default();
        assert_eq!(chunks(&nothing), [false; 4]);
        assert_eq!(reread(&nothing), nothing);

        let sliced = SampleMetadata {
            slices: [slice(0, "Hit 1"), slice(256, "Hit 2")]
                .into_iter()
                .collect(),
            ..SampleMetadata::default()
        };
        assert_eq!(chunks(&sliced), [false, false, true, true]);
        assert_eq!(reread(&sliced), sliced);
        let unlabelled = SampleMetadata {
            slices: [slice(0, ""), slice(256, "")].into_iter().collect(),
            ..SampleMetadata::default()
        };
        assert_eq!(chunks(&unlabelled), [false, false, true, false]);

        // A loop or a range alone gives no key.
        let looped = SampleMetadata {
            looped: Loop::new(SampleLoopMode::Forward, 64, 320),
            ..SampleMetadata::default()
        };
        assert_eq!(chunks(&looped), [false, true, false, false]);
        assert_eq!(reread(&looped), looped);
        let ranged = SampleMetadata {
            keys: KeyRange::new(48, 60),
            ..SampleMetadata::default()
        };
        assert_eq!(chunks(&ranged), [true, false, false, false]);
        assert_eq!(reread(&ranged), ranged);
        let tuned = SampleMetadata {
            fine: FineTune::nearest(12.0),
            ..SampleMetadata::default()
        };
        assert_eq!(chunks(&tuned), [true, false, false, false]);
        assert_eq!(reread(&tuned), tuned);
    }

    #[test]
    fn a_slice_is_read_where_its_cue_is_with_the_first_label_given_for_it() {
        let cue = |id: u32, position: u32, offset: u32| {
            let mut cue = Vec::new();
            cue.extend_from_slice(&id.to_le_bytes());
            cue.extend_from_slice(&position.to_le_bytes());
            cue.extend_from_slice(b"data");
            cue.extend_from_slice(&[0; 8]);
            cue.extend_from_slice(&offset.to_le_bytes());
            cue
        };
        // Three are declared and two are there: one placed in the data, one in the
        // play order alone.
        let mut cues = 3_u32.to_le_bytes().to_vec();
        cues.extend(cue(7, 999, 300));
        cues.extend(cue(9, 120, 0));
        let mut labels = b"adtl".to_vec();
        let labelled = |id: u32, text: &[u8]| [&id.to_le_bytes()[..], text].concat();
        riff::write(&mut labels, b"note", &labelled(7, b"A note\0"));
        riff::write(
            &mut labels,
            b"labl",
            &labelled(7, b"Snare\r\n\t1\0left over"),
        );
        riff::write(&mut labels, b"labl", &labelled(7, b"Again\0"));
        riff::write(&mut labels, b"labl", &labelled(9, b"\x07\0"));
        riff::write(&mut labels, b"labl", &labelled(4, b"No such cue\0"));
        let stated = states(&[(b"cue ", &cues), (b"LIST", &labels)]);
        assert_eq!(&*stated.slices, [slice(120, ""), slice(300, "Snare 1")]);
    }
}
