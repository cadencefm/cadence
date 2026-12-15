//! The decoded samples a score's sampler modules play.

use cadence_sound::sample::{ModuleSampleKey, SampleData};
use std::sync::Arc;

/// The decoded sample of each sampler module that has one, found by the module that
/// plays it. Finding one neither allocates nor waits, so the audio side may ask while it
/// renders.
#[derive(Clone, Debug, Default)]
pub struct SampleBank(Box<[(ModuleSampleKey, Arc<SampleData>)]>);

impl<const N: usize> From<[(ModuleSampleKey, Arc<SampleData>); N]> for SampleBank {
    fn from(samples: [(ModuleSampleKey, Arc<SampleData>); N]) -> Self {
        samples.into_iter().collect()
    }
}

impl FromIterator<(ModuleSampleKey, Arc<SampleData>)> for SampleBank {
    /// Of two samples given for one module the first is kept.
    fn from_iter<I: IntoIterator<Item = (ModuleSampleKey, Arc<SampleData>)>>(samples: I) -> Self {
        let mut samples: Vec<_> = samples.into_iter().collect();
        samples.sort_by_key(|(key, _)| *key);
        samples.dedup_by_key(|(key, _)| *key);
        Self(samples.into_boxed_slice())
    }
}

impl SampleBank {
    /// How many modules have a sample.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Each module that has a sample, with it.
    pub fn iter(&self) -> impl Iterator<Item = (ModuleSampleKey, &Arc<SampleData>)> {
        self.0.iter().map(|(key, sample)| (*key, sample))
    }

    /// A module's sample.
    pub fn get(&self, key: ModuleSampleKey) -> Option<&Arc<SampleData>> {
        self.find(key).map(|(_, sample)| sample)
    }

    /// A module's sample and its place in the bank, to hand to [`Self::at`] the next
    /// time the same module asks.
    pub fn find(&self, key: ModuleSampleKey) -> Option<(usize, &Arc<SampleData>)> {
        let place = self.0.binary_search_by_key(&key, |(held, _)| *held).ok()?;
        let (_, sample) = self.0.get(place)?;
        Some((place, sample))
    }

    /// A module's sample at the place [`Self::find`] gave for it, in this bank or
    /// another. None when the place is not that module's here, and the module is to
    /// find it again.
    pub fn at(&self, place: usize, key: ModuleSampleKey) -> Option<&Arc<SampleData>> {
        let (held, sample) = self.0.get(place)?;
        (*held == key).then_some(sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_dsp::sampler_voice::SampleFrames;
    use cadence_id::{ModuleId, RackId, ZoneId};
    use cadence_sound::sample::SampleMetadata;

    fn of(frames: usize) -> Arc<SampleData> {
        let audio = SampleFrames::new(48_000, vec![0.25; frames].into_boxed_slice(), None);
        Arc::new(SampleData::new(audio.unwrap(), SampleMetadata::default()).unwrap())
    }

    fn key(rack: u64) -> ModuleSampleKey {
        ModuleSampleKey {
            rack: RackId::new(rack).unwrap(),
            zone: ZoneId::new(1).unwrap(),
            module: ModuleId::new(1).unwrap(),
        }
    }

    #[test]
    fn a_bank_finds_a_modules_sample_however_they_were_given() {
        let given = [(30, 30), (10, 10), (20, 20), (10, 99)];
        let bank: SampleBank = given.map(|(rack, frames)| (key(rack), of(frames))).into();
        assert_eq!(bank.len(), 3);
        // Of the two given for one module, the first.
        assert_eq!(bank.get(key(10)).unwrap().frames(), 10);
        assert_eq!(bank.get(key(20)).unwrap().frames(), 20);
        assert_eq!(bank.get(key(30)).unwrap().frames(), 30);
        assert!(bank.get(key(15)).is_none());
        let keys: Vec<_> = bank.iter().map(|(key, _)| key).collect();
        assert_eq!(keys, [key(10), key(20), key(30)]);
        assert!(SampleBank::default().is_empty());
    }

    #[test]
    fn a_place_found_holds_for_as_long_as_it_is_that_modules() {
        let bank: SampleBank = [(key(20), of(20)), (key(30), of(30))].into();
        let (place, sample) = bank.find(key(30)).unwrap();
        assert_eq!(sample.frames(), 30);
        assert_eq!(bank.at(place, key(30)).unwrap().frames(), 30);
        // A bank published with another module before it has moved the place on.
        let wider: SampleBank = [(key(10), of(10)), (key(20), of(20)), (key(30), of(30))].into();
        assert!(wider.at(place, key(30)).is_none());
        assert_eq!(wider.find(key(30)).unwrap().0, place + 1);
        assert!(wider.at(9, key(30)).is_none());
    }
}
