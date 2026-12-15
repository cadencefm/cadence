//! What a RIFF WAVE file states about its sample, read from its chunks and written as
//! chunks: the key it was recorded at and how far off it (`smpl`, `inst`), the keys and
//! velocities it plays on (`inst`), its loop (`smpl`), and its slices (`cue `, with their
//! labels in `LIST`/`adtl`).
//!
//! The first `smpl` and the first `inst` that say anything of the sample are the
//! sample's, and any other is the file's. A `smpl` says something when it gives a key or
//! a loop a sampler here plays, and an `inst` when it gives a key, how far off it, keys or
//! velocities.

pub(crate) mod cues;
pub(crate) mod inst;
mod smpl;

use crate::riff::{Chunk, Chunks, Pieces};
use cadence_notation::note::MidiNote;
use cadence_sound::sample::{Loop, SampleMetadata, SampleSlice, SliceLabel, Tuning};
use inst::Instrument;
use smpl::Smpl;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

/// A semitone as `smpl` counts it: how far above its key a sample is, is a part of this.
const SEMITONE: f64 = 4_294_967_296.0;

/// The most bytes the chunks that state a sample take in a WAV that has nothing of its
/// own in them, as `encode` writes one.
pub(crate) const MOST_BYTES: usize = inst::MOST_BYTES + smpl::MOST_BYTES + cues::MOST_BYTES;

/// The label a file gives in some bytes: their text up to the first NUL, as a slice's
/// label is made of text from outside. A WAV's `labl` and an AIFF's marker name alike.
pub(crate) fn label(text: &[u8]) -> Option<SliceLabel> {
    let text = text.split(|byte| *byte == 0).next().unwrap_or(text);
    SliceLabel::salvaged(&String::from_utf8_lossy(text))
}

/// What a file's chunks state about its sample, gathered as they are read.
#[derive(Default)]
pub(crate) struct Gathered {
    /// The key `smpl` gives, and how far above it the sample is.
    unity: Option<(u8, u32)>,
    instrument: Option<Instrument>,
    looped: Option<Loop>,
    /// Each cue point's identity and frame, in the order given.
    cues: Vec<(u32, usize)>,
    labels: HashMap<u32, SliceLabel>,
}

impl Gathered {
    /// What the sample's instrument chunk says.
    pub(crate) fn instrument(&mut self, said: Instrument) {
        self.instrument = Some(said);
    }

    pub(crate) fn looped(&mut self, looped: Loop) {
        self.looped = Some(looped);
    }

    /// A cue point, or a marker, that may be a slice, at a frame. The first
    /// [`cues::MOST_CUES`] given are taken; false when this one is not.
    pub(crate) fn cue(&mut self, id: u32, frame: usize) -> bool {
        let room = self.cues.len() < cues::MOST_CUES;
        if room {
            self.cues.push((id, frame));
        }
        room
    }

    /// The label a file gives the cue point with this identity, as [`label`] reads it.
    /// The first that makes a label is kept.
    pub(crate) fn label(&mut self, id: u32, text: &[u8]) {
        if let (Entry::Vacant(unlabelled), Some(label)) = (self.labels.entry(id), label(text)) {
            unlabelled.insert(label);
        }
    }

    /// What has been gathered, as what a sample's file states.
    pub(crate) fn finish(self) -> SampleMetadata {
        let Self {
            unity,
            instrument,
            looped,
            cues,
            labels,
        } = self;
        let slice = |(id, frame): (u32, usize)| SampleSlice {
            frame,
            label: labels.get(&id).cloned(),
        };
        let instrument = instrument.unwrap_or_default();
        SampleMetadata {
            tuning: tuning(unity, instrument),
            keys: instrument.keys(),
            velocities: instrument.velocities(),
            looped,
            slices: cues.into_iter().map(slice).collect(),
        }
    }
}

/// What a WAV's chunks state about its sample.
///
/// The sample's `smpl` gives the key and the loop, and the sample's `inst` what an
/// instrument chunk says. The first [`cues::MOST_CUES`] cue points the file declares are
/// read, and a label only of one of those.
pub(crate) fn read<'a>(chunks: impl Iterator<Item = Chunk<'a>> + Clone) -> SampleMetadata {
    let mut gathered = Gathered::default();
    let owned = Owned::of(chunks.clone());
    if let Some(smpl) = owned.smpl.and_then(|(_, chunk)| Smpl::parse(chunk.body)) {
        gathered.unity = smpl.unity();
        gathered.looped = smpl.looped();
    }
    let said = owned
        .inst
        .and_then(|(_, chunk)| Instrument::riff(chunk.body));
    gathered.instrument = said;
    for cue in cues::all_declared(chunks.clone()) {
        if !gathered.cue(cue.id, cue.frame) {
            break;
        }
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

/// Which of a file's chunks are the sample's: the first `smpl` and the first `inst` that
/// say anything of it, each with its place among the file's chunks.
#[derive(Default)]
struct Owned<'a> {
    smpl: Option<(usize, Chunk<'a>)>,
    inst: Option<(usize, Chunk<'a>)>,
}

impl<'a> Owned<'a> {
    fn of(chunks: impl Iterator<Item = Chunk<'a>>) -> Self {
        let mut owned = Self::default();
        for (index, chunk) in chunks.enumerate() {
            match &chunk.id {
                b"smpl" if owned.smpl.is_none() && smpl::says(chunk.body) => {
                    owned.smpl = Some((index, chunk));
                }
                b"inst" if owned.inst.is_none() && inst::says(chunk.body) => {
                    owned.inst = Some((index, chunk));
                }
                _ => {}
            }
        }
        owned
    }

    fn is_smpl(&self, index: usize) -> bool {
        self.smpl.is_some_and(|(at, _)| at == index)
    }

    fn is_inst(&self, index: usize) -> bool {
        self.inst.is_some_and(|(at, _)| at == index)
    }
}

/// Which of what a sample states is changed from what its file states.
#[derive(Clone, Copy)]
pub(super) struct Changed {
    pub tuning: bool,
    pub keys: bool,
    pub velocities: bool,
    pub looped: bool,
    pub slices: bool,
}

impl Changed {
    fn between(was: &SampleMetadata, stated: &SampleMetadata) -> Self {
        Self {
            tuning: was.tuning != stated.tuning,
            keys: was.keys != stated.keys,
            velocities: was.velocities != stated.velocities,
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

/// The chunks that state this of a sample of `frames` at `rate`, and nothing else.
pub(crate) fn written(frames: usize, rate: u32, stated: &SampleMetadata) -> Vec<u8> {
    restate(Chunks::after(&[], 0), frames, rate, stated).assemble(&[])
}

/// What a WAV holds of this, stated of a sample of `frames` at `rate`: it written as
/// chunks of their own and read back. Its tuning, keys and velocities are as a WAV holds
/// them, and what is written of it is what is written of this.
pub(crate) fn held(frames: usize, rate: u32, stated: &SampleMetadata) -> SampleMetadata {
    let chunks = written(frames, rate, stated);
    read(Chunks::after(&chunks, 0))
}

/// The chunks of a WAV of a sample of `frames` at `rate`, restated to state this, which
/// is inside the sample, as `crate::restate` says: the pieces of the chunks, those kept
/// as they were placed where they are in the file.
pub(crate) fn restate(
    chunks: Chunks<'_>,
    frames: usize,
    rate: u32,
    stated: &SampleMetadata,
) -> Pieces {
    let was = read(chunks.clone()).within(frames);
    let changed = Changed::between(&was, stated);
    let owned = Owned::of(chunks.clone());
    let given = Ids::given(chunks.clone());
    let mut fresh = Fresh {
        given: &given,
        next: 1,
    };
    let slicing = changed
        .slices
        .then(|| cues::Slicing::new(chunks.clone(), frames, &was, stated, &mut fresh));
    let smpl = (changed.tuning || changed.looped).then(|| {
        let file = owned.smpl.as_ref().map(|(_, chunk)| chunk);
        smpl::Restated::new(file, rate, stated, changed, &mut fresh)
    });
    let inst = (changed.tuning || changed.keys || changed.velocities).then(|| {
        let file = owned.inst.as_ref().map(|(_, chunk)| chunk);
        inst::Restated::new(file, stated, changed)
    });
    // When the sample's chunk of a kind says nothing, any other that says anything would
    // be read as the sample's.
    let smpl_says = smpl
        .as_ref()
        .map_or(owned.smpl.is_some(), smpl::Restated::says);
    let inst_says = inst
        .as_ref()
        .map_or(owned.inst.is_some(), inst::Restated::says);

    let mut out = Pieces::default();
    let (mut first_cue, mut first_list, mut place) = (true, true, 0);
    let mut walk = chunks.clone();
    for (index, chunk) in walk.by_ref().enumerate() {
        match (&chunk.id, &slicing) {
            (b"smpl", _) if owned.is_smpl(index) => match &smpl {
                Some(smpl) if smpl.blank() => {}
                Some(smpl) => out.chunk(&chunk.id, smpl.body()),
                None => out.copy(&chunk),
            },
            (b"inst", _) if owned.is_inst(index) => match &inst {
                Some(inst) if inst.blank() => {}
                Some(inst) => out.chunk(&chunk.id, inst.body()),
                None => out.copy(&chunk),
            },
            (b"smpl", _) if !smpl_says && smpl::says(chunk.body) => {}
            (b"inst", _) if !inst_says && inst::says(chunk.body) => {}
            (b"cue ", Some(slicing)) => {
                let first = std::mem::replace(&mut first_cue, false);
                match slicing.chunk(&chunk, &mut place, first) {
                    Some(body) => out.chunk(&chunk.id, body),
                    None => out.copy(&chunk),
                }
            }
            (b"LIST", Some(slicing)) if cues::is_adtl(chunk.body) => {
                let first = std::mem::replace(&mut first_list, false);
                match slicing.list(&chunk, first) {
                    Some(body) => out.chunk(&chunk.id, body),
                    None => out.copy(&chunk),
                }
            }
            _ => out.copy(&chunk),
        }
    }

    // What the file has no chunk for.
    let inst = inst.filter(|inst| owned.inst.is_none() && inst.says());
    let smpl = smpl.filter(|smpl| owned.smpl.is_none() && smpl.says());
    let slicing = slicing.as_ref();
    let cue = slicing
        .filter(|_| first_cue)
        .and_then(cues::Slicing::new_chunk);
    let list = slicing
        .filter(|_| first_list)
        .and_then(cues::Slicing::new_list);
    let lacking = [
        (b"inst", inst.map(|inst| inst.body())),
        (b"smpl", smpl.map(|smpl| smpl.body())),
        (b"cue ", cue),
        (b"LIST", list),
    ];
    for (id, body) in lacking {
        if let Some(body) = body {
            out.chunk(id, body);
        }
    }
    out.keep(walk.rest());
    out
}

/// The key a sample was recorded at and how far off it, from what `smpl` and `inst` say.
///
/// `smpl` gives a key and how far above it the sample is, which is read as the key it is
/// nearest. When `smpl` says the sample is on its key, `inst` may still say how far off
/// it is, if it gives that key or none. Without a key from `smpl`, `inst` gives the key
/// and how far off it in whole cents.
fn tuning(unity: Option<(u8, u32)>, instrument: Instrument) -> Tuning {
    let (root, fine) = (instrument.root(), instrument.fine());
    let cents = |fine: Option<i8>| f64::from(fine.unwrap_or(0));
    match unity {
        None => Tuning::nearest(root.and_then(MidiNote::new), cents(fine)),
        Some((key, 0)) => {
            let same = root.is_none_or(|root| root == key);
            Tuning::nearest(MidiNote::new(key), cents(fine.filter(|_| same)))
        }
        Some((key, above)) => {
            let above = f64::from(above) / SEMITONE * 100.0;
            Tuning::nearest(MidiNote::new(key), above)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::inst::NO_KEY;
    use super::*;
    use crate::fixture::{adtl, has, silent, slice, smpl, tone, tuned, words};
    use crate::{decode, encode, riff};
    use cadence_dsp::sampler_voice::SampleLoopMode;
    use cadence_sound::instrument::{KeyRange, MidiVelocities};

    /// What a WAV of silence with these chunks after its audio states.
    fn states(chunks: &[(&[u8; 4], &[u8])]) -> SampleMetadata {
        decode(silent(1_200, chunks), None)
            .unwrap()
            .stated()
            .clone()
    }

    /// What a sample states once written and read back.
    fn reread(stated: &SampleMetadata) -> SampleMetadata {
        let wave = encode(&tone(1_200), stated).unwrap();
        decode(wave, None).unwrap().stated().clone()
    }

    /// A `smpl` that gives a key and how far above it, in parts of a semitone.
    fn above(key: u32, parts: u32) -> Vec<u8> {
        let mut body = smpl(key, &[], &[]);
        body[16..20].copy_from_slice(&parts.to_le_bytes());
        body
    }

    #[test]
    fn a_file_states_its_key_its_range_and_its_loop() {
        // Both chunks give a key: the one in `smpl` is taken.
        let inst = [60, 0, 0, 60, 72, 64, 127];
        let looped = smpl(64, &[[0, 1, 100, 900, 0, 0]], &[]);
        let stated = states(&[(b"inst", &inst), (b"smpl", &looped)]);
        assert_eq!(stated.tuning, tuned(64, 0.0));
        let looped = stated.looped.unwrap();
        let ends = (looped.mode(), looped.start(), looped.end());
        assert_eq!(ends, (SampleLoopMode::PingPong, 100, 901));
        assert_eq!(stated.keys, KeyRange::new(60, 72));
        assert_eq!(stated.velocities, MidiVelocities::new(64, 127));

        // `inst` alone gives a key and how far off it; velocities left at zero are none.
        let stated = states(&[(b"inst", &[55, (-15_i8) as u8, 0, 48, 60, 0, 0])]);
        assert_eq!(stated.tuning, tuned(55, -15.0));
        let ranges = (stated.keys, stated.velocities);
        assert_eq!(ranges, (KeyRange::new(48, 60), None));

        // Keys and velocities out of order are none.
        let stated = states(&[(b"inst", &[60, 0, 0, 80, 50, 100, 20])]);
        assert_eq!((stated.keys, stated.velocities), (None, None));
        // A loop of fewer frames than a loop holds, or one that ends before it starts, is
        // none; one of the fewest is a loop.
        let looped =
            |start, last| states(&[(b"smpl", &smpl(60, &[[0, 0, start, last, 0, 0]], &[]))]).looped;
        let shortest = Loop::MIN_FRAMES as u32;
        assert_eq!(looped(500, 500 + shortest - 2), None);
        assert_eq!(looped(500, 100), None);
        assert!(looped(500, 500 + shortest - 1).is_some());
        // A short `inst` gives a key and nothing else; a key past the top is none.
        assert_eq!(states(&[(b"inst", &[40, 0])]).tuning, tuned(40, 0.0));
        let past = states(&[(b"inst", &[200, 0, 0, 10, 20, 1, 9])]);
        assert_eq!(
            (past.tuning.key(), past.keys),
            (None, KeyRange::new(10, 20))
        );
    }

    #[test]
    fn a_loop_count_says_how_many_loops_a_smpl_gives() {
        let played = [0, 0, 100, 899, 0, 0];
        // One that declares none gives none, whatever follows its header.
        let mut none = smpl(60, &[played], &[]);
        none[28..32].copy_from_slice(&0_u32.to_le_bytes());
        assert_eq!(states(&[(b"smpl", &none)]).looped, None);
        // One that declares more than it holds gives those it holds.
        let mut more = smpl(60, &[played], &[]);
        more[28..32].copy_from_slice(&u32::MAX.to_le_bytes());
        let looped = states(&[(b"smpl", &more)]).looped;
        assert_eq!(looped, Loop::new(SampleLoopMode::Forward, 100, 900));
    }

    #[test]
    fn a_range_is_unset_only_when_all_four_of_its_bytes_are_zero() {
        let ranges = |[low, high, soft, hard]: [u8; 4]| {
            let stated = states(&[(b"inst", &[60, 0, 0, low, high, soft, hard])]);
            (stated.keys, stated.velocities)
        };
        let some = MidiVelocities::new(1, 127);
        assert_eq!(ranges([0, 0, 0, 0]), (None, None));
        assert_eq!(ranges([0, 0, 1, 127]), (KeyRange::only(0), some));
        assert_eq!(ranges([0, 0, 0, 127]), (KeyRange::only(0), None));
        assert_eq!(ranges([36, 36, 0, 0]), (KeyRange::only(36), None));
        // Every key and every velocity are none.
        assert_eq!(ranges([0, 127, 0, 127]), (None, None));
        assert_eq!(ranges([0, 127, 1, 127]), (None, some));

        // So each is written as what reads back as it.
        for keys in [
            KeyRange::only(0),
            KeyRange::new(0, 12),
            KeyRange::only(127),
            None,
        ] {
            for velocities in [None, MidiVelocities::new(1, 127), MidiVelocities::new(1, 1)] {
                let stated = SampleMetadata {
                    tuning: tuned(36, 0.0),
                    keys,
                    velocities,
                    ..SampleMetadata::default()
                };
                assert_eq!(reread(&stated), stated);
            }
        }
        let every = SampleMetadata {
            keys: Some(KeyRange::ALL),
            velocities: MidiVelocities::new(0, 127),
            ..SampleMetadata::default()
        };
        assert_eq!(reread(&every), SampleMetadata::default());
    }

    #[test]
    fn the_first_smpl_and_inst_that_say_anything_are_the_samples() {
        let said = smpl(64, &[[2, 0, 20, 399, 0, 0]], &[]);
        let (key, looped) = (
            MidiNote::new(64),
            Loop::new(SampleLoopMode::Forward, 20, 400),
        );
        // A `smpl` with no key and no loop a sampler plays says nothing: of the shortest,
        // or with a loop that goes no way a sampler plays.
        let unkeyed = smpl(u32::MAX, &[], &[]);
        let unplayed = smpl(200, &[[1, 7, 10, 99, 0, 0]], &[]);
        for nothing in [&unkeyed, &unplayed] {
            let stated = states(&[(b"smpl", nothing), (b"smpl", &said)]);
            assert_eq!((stated.tuning.key(), stated.looped), (key, looped));
        }
        // One that gives a key or a loop says something, and a later one is the file's.
        let keyed = smpl(60, &[], &[]);
        let stated = states(&[(b"smpl", &keyed), (b"smpl", &said)]);
        assert_eq!(
            (stated.tuning.key(), stated.looped),
            (MidiNote::new(60), None)
        );
        let only_looped = smpl(u32::MAX, &[[1, 0, 5, 9, 0, 0]], &[]);
        let stated = states(&[(b"smpl", &only_looped), (b"smpl", &said)]);
        let first = Loop::new(SampleLoopMode::Forward, 5, 10);
        assert_eq!((stated.tuning.key(), stated.looped), (None, first));

        // An `inst` with no key, nothing off it and no range says nothing.
        let unset = [NO_KEY, 0, 0, 0, 0, 0, 0];
        let every = [NO_KEY, 0, 0, 0, 127, 0, 127];
        for nothing in [&unset[..], &every, &[NO_KEY, 0]] {
            let stated = states(&[(b"inst", nothing), (b"inst", &[60, 5])]);
            assert_eq!(stated.tuning, tuned(60, 5.0));
        }
        // How far off no key says something.
        let stated = states(&[(b"inst", &[NO_KEY, 3]), (b"inst", &[60, 5])]);
        assert_eq!(stated.tuning, Tuning::nearest(None, 3.0));
    }

    #[test]
    fn a_tuning_is_read_as_the_key_it_is_nearest() {
        let on = smpl(60, &[], &[]);
        // When `smpl` puts a sample on its key, `inst` says how far off it, when it gives
        // that key or none.
        let read = |inst: &[u8], smpl: &[u8]| states(&[(b"inst", inst), (b"smpl", smpl)]).tuning;
        assert_eq!(read(&[72, 10], &on), tuned(60, 0.0));
        assert_eq!(read(&[60, 10], &on), tuned(60, 10.0));
        assert_eq!(read(&[NO_KEY, 10], &on), tuned(60, 10.0));
        // Above its key, `smpl` alone says where, read as the key it is nearest.
        assert_eq!(read(&[60, 10], &above(60, 1 << 30)), tuned(60, 25.0));
        assert_eq!(read(&[60, 10], &above(60, 3 << 30)), tuned(61, -25.0));
        assert_eq!(read(&[60, 10], &above(127, 3 << 30)), tuned(127, 50.0));
        // Without a key from `smpl`, `inst` gives it, read as the key it is nearest too.
        assert_eq!(read(&[60, (-50_i8) as u8], &[]), tuned(59, 50.0));
        assert_eq!(read(&[0, (-50_i8) as u8], &[]), tuned(0, -50.0));
        assert_eq!(read(&[NO_KEY, 99], &[]), Tuning::nearest(None, 50.0));
    }

    #[test]
    fn a_tuning_is_written_in_both_chunks() {
        let said = |tuning: Tuning| {
            let stated = SampleMetadata {
                tuning,
                ..SampleMetadata::default()
            };
            let wave = encode(&tone(64), &stated).unwrap();
            let chunk = |id: &[u8; 4]| riff::wave(&wave).unwrap().find(|chunk| &chunk.id == id);
            let inst = chunk(b"inst").map(|chunk| (chunk.body[0], chunk.body[1] as i8));
            let smpl = chunk(b"smpl").and_then(|chunk| {
                Some((riff::le_u32(chunk.body, 12)?, riff::le_u32(chunk.body, 16)?))
            });
            (inst, smpl)
        };
        assert_eq!(
            said(tuned(60, -25.0)),
            (Some((60, -25)), Some((59, 3 << 30)))
        );
        assert_eq!(said(tuned(60, 50.0)), (Some((60, 50)), Some((60, 1 << 31))));
        assert_eq!(said(tuned(60, 0.0)), (Some((60, 0)), Some((60, 0))));
        // `smpl` gives nothing below its lowest key, and `inst` says how far below it.
        assert_eq!(said(tuned(0, -50.0)), (Some((0, -50)), Some((0, 0))));
        // With no key, `inst` alone says how far off.
        assert_eq!(
            said(Tuning::nearest(None, 12.4)),
            (Some((NO_KEY, 12)), None)
        );
        assert_eq!(said(Tuning::default()), (None, None));
        // A pitch a part of a semitone short of a key is written as on it.
        assert_eq!(said(tuned(60, -1e-9)), (Some((60, 0)), Some((60, 0))));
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
            tuning: Tuning::nearest(None, 12.0),
            ..SampleMetadata::default()
        };
        assert_eq!(chunks(&tuned), [true, false, false, false]);
        assert_eq!(reread(&tuned), tuned);
    }

    #[test]
    fn a_slice_is_read_where_its_cue_is_with_the_first_label_given_for_it() {
        // Three are declared and two are there: one placed in the data, one in the play
        // order alone.
        let placed = [words(&[7, 999]), b"data".to_vec(), words(&[0, 0, 300])].concat();
        let ordered = [words(&[9, 120]), b"data".to_vec(), words(&[0, 0, 0])].concat();
        let points = [words(&[3]), placed, ordered].concat();
        let notes = adtl(&[
            (b"note", 7, b"A note\0"),
            (b"labl", 7, b"Snare\r\n\t1\0left over"),
            (b"labl", 7, b"Again\0"),
            (b"labl", 9, b"\x07\0"),
            (b"labl", 9, b"Kick\0"),
            (b"labl", 4, b"No such cue\0"),
        ]);
        let stated = states(&[(b"cue ", &points), (b"LIST", &notes)]);
        assert_eq!(&*stated.slices, [slice(120, "Kick"), slice(300, "Snare 1")]);
    }
}
