//! The decoded samples a score needs, keyed by the module that plays each.
use cadence_sound::rack::ModuleSampleKey;
use cadence_sound::sample::SampleData;
use std::sync::Arc;

pub type SampleBank = Vec<(ModuleSampleKey, Arc<SampleData>)>;

/// Sort a [`SampleBank`] in ascending key order (deduplicating duplicate keys,
/// preserving the first entry per key) so real-time audio lookups run in strict
/// `O(log N)` binary search with zero allocations.
#[inline]
pub fn sort_sample_bank(bank: &mut SampleBank) {
    if !bank.is_sorted_by_key(|(key, _)| *key) {
        bank.sort_by_key(|(key, _)| *key);
    }
    bank.dedup_by_key(|(key, _)| *key);
}

/// Strict `O(log N)` binary-search lookup inside a sorted [`SampleBank`],
/// returning `(slot_index, &Arc<SampleData>)`.
#[inline]
pub fn lookup_sample_in_bank(
    bank: &[(ModuleSampleKey, Arc<SampleData>)],
    key: ModuleSampleKey,
) -> Option<(usize, &Arc<SampleData>)> {
    debug_assert!(
        bank.is_sorted_by_key(|(id, _)| *id),
        "SampleBank must be sorted by key before binary-search lookup"
    );
    bank.binary_search_by_key(&key, |(id, _)| *id)
        .ok()
        .map(|idx| (idx, &bank[idx].1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_dsp::sampler_voice::SampleFrames;

    #[test]
    fn sample_bank_sort_dedup_and_binary_search_lookup() {
        let mk = |name: &str, frames: usize| {
            Arc::new(SampleData {
                path_label: format!("{name}.wav"),
                resolved_path: std::path::PathBuf::from(format!("{name}.wav")),
                name: name.into(),
                channels: 1,
                audio: SampleFrames::new(48_000, vec![0.25; frames].into_boxed_slice(), None)
                    .expect("a mono buffer has no second channel to mismatch"),
                peaks: vec![(0.25, 0.25); 1].into_boxed_slice(),
                meta: cadence_sound::sample::SampleMetadata::default(),
            })
        };
        let k10 = cadence_sound::rack::module_sample_key(10, 1, 1);
        let k15 = cadence_sound::rack::module_sample_key(15, 1, 1);
        let k20 = cadence_sound::rack::module_sample_key(20, 1, 1);
        let k30 = cadence_sound::rack::module_sample_key(30, 1, 1);
        let mut bank: SampleBank = vec![
            (k30, mk("thirty", 30)),
            (k10, mk("ten-first", 10)),
            (k20, mk("twenty", 20)),
            (k10, mk("ten-dup", 99)),
        ];
        sort_sample_bank(&mut bank);
        assert_eq!(bank.len(), 3);
        assert_eq!(bank[0].0, k10);
        assert_eq!(
            bank[0].1.audio.frames(),
            10,
            "stable sort + dedup preserves first entry"
        );
        assert_eq!(bank[1].0, k20);
        assert_eq!(bank[2].0, k30);

        let (idx, data) = lookup_sample_in_bank(&bank, k20).expect("present key");
        assert_eq!(idx, 1);
        assert_eq!(data.audio.frames(), 20);
        assert!(lookup_sample_in_bank(&bank, k15).is_none());
    }
}
