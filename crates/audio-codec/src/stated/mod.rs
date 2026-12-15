//! What a RIFF WAVE file states about its sample, read from its chunks and written as
//! chunks: the key it was recorded at and how far off it (`smpl`, `inst`), the keys and
//! velocities it plays on (`inst`), its loop (`smpl`), and its slices (`cue `, with their
//! labels in `LIST`/`adtl`). The first `smpl` and the first `inst` that say anything are
//! the sample's; any other is the file's.
//!
//! A file is restated by changing, in those chunks, what the metadata owns and what is
//! changed of it, and keeping the rest as it was: in `smpl` the maker's and the
//! timecode's fields, every loop but the sample's, and what the sampler keeps; in `inst`
//! the gain; in `cue ` every cue point that is not a slice's, and what follows the points
//! a chunk declares; in `adtl` what is noted of each cue point that is still there.

pub(crate) mod cues;
pub(crate) mod inst;
mod smpl;

use crate::riff::{self, Chunk, Chunks};
use cadence_notation::note::MidiNote;
use cadence_sound::sample::{FineTune, Loop, SampleMetadata, SampleSlice, SliceLabel};
use inst::Instrument;
use smpl::Smpl;
use std::collections::{HashMap, HashSet};

/// A semitone as `smpl` counts it: how far above its key a sample is, is a part of this.
const SEMITONE: f64 = 4_294_967_296.0;

/// The most bytes the chunks that state a sample take in a WAV that has nothing of its
/// own in them, as `encode` writes one.
pub(crate) const MOST_BYTES: usize = inst::MOST_BYTES + smpl::MOST_BYTES + cues::MOST_BYTES;

/// What a file's chunks state about its sample, gathered as they are read.
#[derive(Default)]
pub(crate) struct Gathered {
    /// The key `smpl` gives, and how far above it the sample is.
    unity: Option<(u8, u32)>,
    instrument: Instrument,
    looped: Option<Loop>,
    /// Each cue point's identity and frame, in the order given.
    cues: Vec<(u32, usize)>,
    labels: HashMap<u32, SliceLabel>,
}

impl Gathered {
    /// What the sample's instrument chunk says.
    pub(crate) fn instrument(&mut self, said: Instrument) {
        self.instrument = said;
    }

    pub(crate) fn looped(&mut self, looped: Loop) {
        self.looped = Some(looped);
    }

    /// A slice: a cue point, or a marker, at a frame.
    pub(crate) fn cue(&mut self, id: u32, frame: usize) {
        self.cues.push((id, frame));
    }

    /// A label for the cue point with this identity. The first given is kept.
    pub(crate) fn label(&mut self, id: u32, text: &[u8]) {
        if let Some(label) = SliceLabel::salvaged(&String::from_utf8_lossy(text)) {
            self.labels.entry(id).or_insert(label);
        }
    }

    /// What has been gathered, as what a sample's file states.
    ///
    /// A range of every key, or of every velocity, states nothing: `inst` has no way to
    /// leave either out, so a file that gives its key gives them too.
    pub(crate) fn finish(self) -> SampleMetadata {
        let Self {
            unity,
            instrument,
            looped,
            cues,
            labels,
        } = self;
        let (root, fine) = tuning(unity, instrument);
        let slice = |(id, frame): (u32, usize)| SampleSlice {
            frame,
            label: labels.get(&id).cloned(),
        };
        SampleMetadata {
            root,
            fine,
            keys: instrument.keys(),
            velocities: instrument.velocities(),
            looped,
            slices: cues.into_iter().map(slice).collect(),
        }
    }
}

/// What a WAV's chunks state about its sample.
///
/// The first `smpl` long enough to say anything gives the key and the loop, and the
/// first `inst` long enough to give a key gives what an instrument chunk says. The first
/// [`cues::MOST_CUES`] cue points the file declares are read, and a label only of one
/// of those.
pub(crate) fn read<'a>(chunks: impl Iterator<Item = Chunk<'a>> + Clone) -> SampleMetadata {
    let mut gathered = Gathered::default();
    let (mut smpl, mut instrument) = (None, None);
    for chunk in chunks.clone() {
        match &chunk.id {
            b"smpl" if smpl.is_none() => smpl = Smpl::parse(chunk.body),
            b"inst" if instrument.is_none() => instrument = Instrument::riff(chunk.body),
            b"cue " => {
                let room = cues::MOST_CUES.saturating_sub(gathered.cues.len());
                for cue in cues::declared(chunk.body).take(room) {
                    gathered.cue(cue.id, cue.frame);
                }
            }
            _ => {}
        }
    }
    if let Some(smpl) = smpl {
        gathered.unity = smpl.unity();
        gathered.looped = smpl.looped();
    }
    if let Some(said) = instrument {
        gathered.instrument(said);
    }
    let read: HashSet<u32> = gathered.cues.iter().map(|(id, _)| *id).collect();
    for chunk in chunks {
        if &chunk.id == b"LIST" && cues::is_adtl(chunk.body) {
            for (id, text) in cues::labels(chunk.body) {
                if read.contains(&id) {
                    gathered.label(id, text);
                }
            }
        }
    }
    gathered.finish()
}

/// The body of one of the chunks that are the sample's, restated, and whether it says
/// anything: one that says nothing need not be written.
pub(super) struct Body {
    bytes: Vec<u8>,
    says: bool,
}

impl Body {
    /// What is written in place of the sample's chunk: nothing when it says nothing,
    /// unless `another` of its kind would then be read as the sample's.
    fn in_place(&self, another: bool) -> Option<Vec<u8>> {
        (self.says || another).then(|| self.bytes.clone())
    }
}

/// Which of what a sample states is changed from what its file states.
#[derive(Clone, Copy)]
pub(super) struct Changed {
    /// Its key, how far off it, and the keys and velocities it plays on.
    pub tuning: bool,
    pub looped: bool,
    pub slices: bool,
}

impl Changed {
    fn between(was: &SampleMetadata, stated: &SampleMetadata) -> Self {
        let tuning =
            |stated: &SampleMetadata| (stated.root, stated.fine, stated.keys, stated.velocities);
        Self {
            tuning: tuning(was) != tuning(stated),
            looped: was.looped != stated.looped,
            slices: was.slices != stated.slices,
        }
    }
}

/// Identities, each once, in order.
#[derive(Default)]
pub(super) struct Ids(Vec<u32>);

impl Ids {
    fn new(mut ids: Vec<u32>) -> Self {
        ids.sort_unstable();
        ids.dedup();
        Self(ids)
    }

    pub fn has(&self, id: u32) -> bool {
        self.0.binary_search(&id).is_ok()
    }

    /// Every identity a WAV's chunks give anything: each cue point they hold, declared
    /// or not, each loop of each `smpl`, and each cue point an `adtl` note is about.
    fn given(file: Chunks<'_>) -> Self {
        let mut ids = Vec::new();
        for chunk in file {
            match &chunk.id {
                b"cue " => ids.extend(cues::identities(chunk.body)),
                b"smpl" => ids.extend(smpl::identities(chunk.body)),
                b"LIST" if cues::is_adtl(chunk.body) => ids.extend(cues::noted(chunk.body)),
                _ => {}
            }
        }
        Self::new(ids)
    }
}

/// Identities for what is new, counted up from 1 past every one a file gives anything.
pub(super) struct Fresh<'t> {
    given: &'t Ids,
    next: u32,
}

impl Fresh<'_> {
    pub fn next(&mut self) -> u32 {
        // A file gives fewer identities than there are, and far fewer are asked for than
        // that leaves, so one is always found.
        let found = (self.next..=u32::MAX).find(|id| !self.given.has(*id));
        let id = found.unwrap_or(u32::MAX);
        self.next = id.saturating_add(1);
        id
    }
}

/// What of a file, beside what its sample states, is kept where it could be read as the
/// sample's: the loops of the sample's `smpl` after the sample's loop, and the cue points
/// that are not the sample's slices', with what is noted of them.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Keep {
    loops: bool,
    cues: bool,
}

/// Where the chunks that are the sample's are among a file's, and whether another
/// would be read as the sample's were that one not there.
#[derive(Default)]
struct Owned {
    smpl: Option<usize>,
    inst: Option<usize>,
    another_smpl: bool,
    another_inst: bool,
}

impl Owned {
    fn of(file: Chunks<'_>) -> Self {
        let mut owned = Self::default();
        for (index, chunk) in file.enumerate() {
            let (first, another) = match &chunk.id {
                b"smpl" if Smpl::parse(chunk.body).is_some() => {
                    (&mut owned.smpl, &mut owned.another_smpl)
                }
                b"inst" if Instrument::riff(chunk.body).is_some() => {
                    (&mut owned.inst, &mut owned.another_inst)
                }
                _ => continue,
            };
            match first {
                Some(_) => *another = true,
                None => *first = Some(index),
            }
        }
        owned
    }
}

/// The chunks that state this of a sample of `frames` at `rate`, and nothing else.
pub(crate) fn written(frames: usize, rate: u32, stated: &SampleMetadata) -> Vec<u8> {
    let nothing = SampleMetadata::default();
    restate(Chunks::after(&[], 0), frames, rate, &nothing, stated)
}

/// What a file that states this of a sample of `frames` at `rate` is read as stating:
/// a tuning as the key it is nearest, and as finely as the chunks give it, keys and
/// velocities that cover every one as none, and the rest as it is.
pub(crate) fn held(frames: usize, rate: u32, stated: &SampleMetadata) -> SampleMetadata {
    let written = written(frames, rate, stated);
    read(Chunks::after(&written, 0)).within(frames)
}

/// The chunks of a WAV, which state `was` of its sample of `frames` at `rate`, restated
/// to state this. `stated` is inside the sample.
///
/// What is changed of the sample is written in the chunks that are the sample's, and
/// every other chunk is written as it was, in its place. Where its tuning is changed,
/// the sample's `smpl` and `inst` are restated, and are what [`held`] says of it; its
/// loop and its slices are read back as they are stated. A chunk the sample's chunks are
/// restated into, and that is not there, follows the rest; one left saying nothing is
/// not written, unless another of its kind would then be read as the sample's.
///
/// The file's other loops in the sample's `smpl`, and the file's own cue points with
/// what is noted of them, are kept, unless one of them would then be read as the
/// sample's: of loops, where no loop is stated and the next is one a sampler here plays;
/// of cue points, where one is at a frame that would then be read as a slice, or would
/// give its label to a slice that has none. Then every one of that kind goes.
pub(crate) fn restate(
    file: Chunks<'_>,
    frames: usize,
    rate: u32,
    was: &SampleMetadata,
    stated: &SampleMetadata,
) -> Vec<u8> {
    let changed = Changed::between(was, stated);
    let given = Ids::given(file.clone());
    let mut keep = Keep {
        loops: true,
        cues: true,
    };
    loop {
        let written = compose(file.clone(), rate, was, stated, changed, keep, &given);
        let read = read(Chunks::after(&written, 0)).within(frames);
        let held = Keep {
            loops: keep.loops && read.looped == stated.looped,
            cues: keep.cues && read.slices == stated.slices,
        };
        if held == keep {
            return written;
        }
        keep = held;
    }
}

/// The chunks of a WAV restated as [`restate`] says, keeping what `keep` says of what
/// could be read as the sample's.
fn compose(
    file: Chunks<'_>,
    rate: u32,
    was: &SampleMetadata,
    stated: &SampleMetadata,
    changed: Changed,
    keep: Keep,
    given: &Ids,
) -> Vec<u8> {
    let owned = Owned::of(file.clone());
    let body = |index: Option<usize>| {
        let chunk = index.and_then(|index| file.clone().nth(index));
        chunk.map(|chunk| chunk.body)
    };
    let mut fresh = Fresh { given, next: 1 };
    let cues = changed
        .slices
        .then(|| cues::Restated::new(file.clone(), was, stated, keep.cues, &mut fresh));
    let smpl = (changed.tuning || changed.looped).then(|| {
        let file = body(owned.smpl);
        Smpl::restated(file, rate, stated, changed, keep.loops, &mut fresh)
    });
    let inst = changed
        .tuning
        .then(|| inst::restated(body(owned.inst), stated));

    let mut out = Vec::new();
    let (mut place, mut first_cue, mut first_list) = (0, true, true);
    let mut chunks = file.clone();
    for (index, chunk) in chunks.by_ref().enumerate() {
        let restated = match (&chunk.id, &cues) {
            (b"smpl", _) if Some(index) == owned.smpl && smpl.is_some() => smpl
                .as_ref()
                .and_then(|body| body.in_place(owned.another_smpl)),
            (b"inst", _) if Some(index) == owned.inst && inst.is_some() => inst
                .as_ref()
                .and_then(|body| body.in_place(owned.another_inst)),
            (b"cue ", Some(cues)) => {
                let first = std::mem::replace(&mut first_cue, false);
                cues.chunk(chunk.body, &mut place, first)
            }
            (b"LIST", Some(cues)) if cues::is_adtl(chunk.body) => {
                let first = std::mem::replace(&mut first_list, false);
                cues.list(chunk.body, first)
            }
            _ => {
                riff::copy(&mut out, &chunk);
                continue;
            }
        };
        if let Some(body) = restated {
            riff::write(&mut out, &chunk.id, &body);
        }
    }
    let new = |owner: Option<usize>, body: &Option<Body>| {
        let body = body.as_ref().filter(|body| owner.is_none() && body.says);
        body.map(|body| body.bytes.clone())
    };
    let cue = cues
        .as_ref()
        .filter(|_| first_cue)
        .and_then(|cues| cues.new_chunk());
    let list = cues
        .as_ref()
        .filter(|_| first_list)
        .and_then(|cues| cues.new_list());
    let needed = [
        (b"inst", new(owned.inst, &inst)),
        (b"smpl", new(owned.smpl, &smpl)),
        (b"cue ", cue),
        (b"LIST", list),
    ];
    for (id, body) in needed {
        if let Some(body) = body {
            riff::write(&mut out, id, &body);
        }
    }
    out.extend_from_slice(chunks.rest());
    out
}

/// The key a sample was recorded at and how far off it, from what `smpl` and `inst` say.
///
/// `smpl` gives a key and how far above it the sample is, so a sample below its key is
/// given as above the key beneath. It is read back as the key it is nearest. When `smpl`
/// says the sample is on its key, `inst` may still say how far off it is, if it is the
/// same key that `inst` gives.
fn tuning(unity: Option<(u8, u32)>, instrument: Instrument) -> (Option<MidiNote>, FineTune) {
    let (root, fine) = (instrument.root(), instrument.fine());
    let cents = |fine: Option<i8>| fine.map_or(FineTune::default(), |fine| tuned(f32::from(fine)));
    let Some((key, above)) = unity else {
        return (root.and_then(MidiNote::new), cents(fine));
    };
    if above == 0 {
        let same = root.is_none_or(|root| root == key);
        return (MidiNote::new(key), cents(fine.filter(|_| same)));
    }
    let above = (f64::from(above) / SEMITONE * 100.0) as f32;
    // At half a semitone either key is as near, and `inst` may say which was meant.
    let halfway =
        above >= 49.999 && root == Some(key.saturating_add(1)) && fine.is_some_and(|fine| fine < 0);
    if (above > 50.0 || halfway) && key < MidiNote::HIGHEST.get() {
        (MidiNote::new(key + 1), tuned(above - 100.0))
    } else {
        (MidiNote::new(key), tuned(above))
    }
}

fn tuned(cents: f32) -> FineTune {
    FineTune::nearest(cents)
}

#[cfg(test)]
mod tests {
    use super::inst::NO_KEY;
    use super::*;
    use crate::fixture::{appended, has, tone};
    use crate::{decode, encode};
    use cadence_dsp::sampler_voice::SampleLoopMode;
    use cadence_sound::instrument::{KeyRange, MidiVelocities};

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
