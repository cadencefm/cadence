//! Zones and instruments made from samples: one sample loaded into a zone, many laid
//! out across the keys, and one cut at its slices into the pads of a kit.
//!
//! What is decided here is what an instrument of samples is: each zone's root, keys
//! and velocities. Nothing here reads a file; a sample arrives read, as [`SampleData`].

use super::graph::{self, Graph};
use super::modules::{ModuleKind, ModuleKindTag, SamplerModule};
use super::range::{ChokeGroup, KeyRange, MidiVelocities, VelocityRange, TOP_KEY};
use super::voice::PitchTracking;
use super::{Instrument, KitName, PartName, Zone, MAX_ZONES};
use crate::sample::{parse_filename_midi, SampleData, SliceMarker};
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_id::{ModuleId, ZoneId};
use cadence_notation::name;
use cadence_notation::name::Name;
use cadence_notation::note::MidiNote;

/// The key the first pad of a kit made here is on, with the rest on the keys above.
const FIRST_PAD: u8 = 36;

/// Where a sample that states no pitch is rooted when it is played by pitch: middle C,
/// or the nearest key above it, and then below it, that no other sample is rooted at.
const FIRST_UNPITCHED: u8 = 60;

/// A sample to put in a zone: what it is called, where its file is, and the sample
/// itself as decoded.
#[derive(Clone, Copy, Debug)]
pub struct Sample<'a> {
    pub name: &'a str,
    pub path: &'a str,
    pub data: &'a SampleData,
}

impl Sample<'_> {
    /// The key the sample was recorded at: the one its file states, or else one that
    /// its name or the name of its file spells (`Piano C3`). Nothing when neither says.
    pub fn pitch(&self) -> Option<u8> {
        let stated = self.data.stated().tuning.key().map(MidiNote::get);
        let named = || parse_filename_midi(self.name).or_else(|| parse_filename_midi(self.path));
        stated.or_else(named)
    }

    /// The keys the file says the sample plays on.
    fn keys(&self) -> Option<KeyRange> {
        self.data.stated().keys
    }

    /// The velocities the file says the sample answers to.
    fn velocities(&self) -> Option<VelocityRange> {
        self.data.stated().velocities.map(VelocityRange::from)
    }

    /// The softest velocity the file says it answers to, as MIDI numbers it.
    fn softest(&self) -> u8 {
        let stated = self.data.stated().velocities;
        stated.map_or(0, MidiVelocities::low)
    }
}

/// Why samples were not made into an instrument.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// There were no samples.
    NoSamples,
    /// The sampler has no sample to cut.
    NoSample,
    /// The sample has no slices where it plays.
    NoSlices,
    /// A sampler did not take what a sample gave it.
    Sampler(graph::Refused),
}

impl From<graph::Refused> for Refused {
    fn from(refused: graph::Refused) -> Self {
        Self::Sampler(refused)
    }
}

impl Zone {
    /// A zone that plays one sample, at its [pitch](Sample::pitch) and on the keys and
    /// velocities its file states. A sample of no pitch is rooted at `unpitched`, and
    /// one whose file states no keys plays on its root alone.
    pub fn from_sample(
        name: PartName,
        sample: &Sample<'_>,
        unpitched: u8,
    ) -> Result<Self, graph::Refused> {
        let mut zone = Self::sample_player(name);
        zone.move_root(unpitched.min(TOP_KEY));
        zone.set_keys(KeyRange::nearest(
            sample.pitch().unwrap_or(zone.playing().root_midi()),
        ));
        zone.load_sample(Graph::SAMPLER, sample)?;
        Ok(zone)
    }

    /// Loads a sample into one of the zone's samplers, which takes the tuning, loop and
    /// slices the file states and is rooted at the sample's [pitch](Sample::pitch), or
    /// where the zone is when the sample has none.
    ///
    /// When it is the zone's first sampler, and no other holds a sample, the zone
    /// follows it: its root moves to the sample's, as far as its other samplers'
    /// roots can follow, and it takes the keys and velocities the file states.
    pub fn load_sample(
        &mut self,
        module: ModuleId,
        sample: &Sample<'_>,
    ) -> Result<(), graph::Refused> {
        let root = sample.pitch().unwrap_or(self.playing().root_midi());
        let (leads, loaded) = {
            let graph = self.graph();
            let Some(sampler) = graph.sampler(module) else {
                return Err(match graph.module(module) {
                    Some(other) => graph::Refused::OtherKind {
                        module,
                        is: other.kind.tag(),
                        offered: ModuleKindTag::Sampler,
                    },
                    None => graph::Refused::NoModule(module),
                });
            };
            let mut sampler = sampler.clone();
            sampler.load(sample.path.to_owned(), sample.data, root);
            let mut samplers = graph.samplers();
            let first = samplers.next().map(|(id, _)| id);
            let leads = first == Some(module) && samplers.all(|(_, other)| other.path.is_none());
            (leads, ModuleKind::Sampler(sampler))
        };
        // The sampler takes its sample and the sample's root, or refuses it and nothing
        // moves. Where it leads, the zone's root then goes to it, taking every other
        // sampler's root along, which cannot be refused.
        self.graph_mut().set_settings(module, loaded)?;
        if leads {
            self.follow_root(module, root);
            if let Some(keys) = sample.keys() {
                self.set_keys(keys);
            }
            if let Some(velocities) = sample.velocities() {
                self.set_velocities(velocities);
            }
        }
        Ok(())
    }
}

/// A sample and where it was found to belong among the keys.
struct Placed<'a> {
    sample: &'a Sample<'a>,
    root: u8,
    /// Whether the sample has a pitch.
    pitched: bool,
    /// Whether the file states the keys it plays on.
    keyed: bool,
    given: usize,
}

impl Instrument {
    /// A multisample or a kit: one zone for each sample.
    ///
    /// One sample alone, or samples of which any has a [pitch](Sample::pitch), are
    /// played by pitch, as a sampler plays a sample put on it. The zones are put in
    /// order of pitch, each sample of no pitch rooted at middle C or the nearest key
    /// above it, and then below it, that no other sample is rooted at; and each takes
    /// the keys out to halfway toward its neighbours unless its file states its keys,
    /// so that one sample alone answers every key. Two or more samples none of
    /// which has a pitch make a kit, each on one key from C2 up. Of more samples than an
    /// instrument has zones, those with a pitch are taken before those without, evenly
    /// through them in order of pitch when they are too many themselves, and those without from
    /// the front, as the pads of a kit are; so no two samples taken share a key unless
    /// their files give them one pitch.
    pub fn from_samples(samples: &[Sample<'_>]) -> Result<Self, Refused> {
        if samples.is_empty() {
            return Err(Refused::NoSamples);
        }
        let mut placed: Vec<Placed<'_>> = samples
            .iter()
            .enumerate()
            .map(|(given, sample)| {
                let pitch = sample.pitch();
                Placed {
                    sample,
                    root: pitch.map_or(0, |pitch| pitch.min(TOP_KEY)),
                    pitched: pitch.is_some(),
                    keyed: sample.keys().is_some(),
                    given,
                }
            })
            .collect();
        let by_pitch = placed.len() == 1 || placed.iter().any(|sample| sample.pitched);
        if by_pitch {
            let in_order = |a: &Placed<'_>, b: &Placed<'_>| {
                a.root
                    .cmp(&b.root)
                    .then_with(|| a.sample.softest().cmp(&b.sample.softest()))
                    .then_with(|| a.sample.name.cmp(b.sample.name))
                    .then_with(|| a.given.cmp(&b.given))
            };
            // Which samples are taken is settled before one of no pitch is given a
            // key, so each of those taken has a key to itself.
            let (mut pitched, mut unpitched): (Vec<_>, Vec<_>) =
                placed.into_iter().partition(|sample| sample.pitched);
            pitched.sort_by(in_order);
            if pitched.len() > MAX_ZONES {
                let last = pitched.len() - 1;
                let mut at = 0;
                pitched.retain(|_| {
                    let kept = (0..MAX_ZONES).any(|pick| pick * last / (MAX_ZONES - 1) == at);
                    at += 1;
                    kept
                });
            }
            unpitched.truncate(MAX_ZONES - pitched.len());
            let mut rooted = [false; TOP_KEY as usize + 1];
            for sample in &pitched {
                rooted[usize::from(sample.root)] = true;
            }
            let near_middle_c = (FIRST_UNPITCHED..=TOP_KEY).chain((0..FIRST_UNPITCHED).rev());
            let free = near_middle_c.filter(|&key| !rooted[usize::from(key)]);
            for (sample, key) in unpitched.iter_mut().zip(free) {
                sample.root = key;
            }
            placed = pitched;
            placed.append(&mut unpitched);
            placed.sort_by(in_order);
        } else {
            placed.truncate(MAX_ZONES);
            for (at, sample) in placed.iter_mut().enumerate() {
                sample.root = pad_key(at);
            }
        }
        let mut roots: Vec<u8> = placed
            .iter()
            .filter(|sample| by_pitch && !sample.keyed)
            .map(|sample| sample.root)
            .collect();
        roots.sort_unstable();
        roots.dedup();

        let mut names: Vec<PartName> = Vec::with_capacity(placed.len());
        let mut zones = Vec::with_capacity(placed.len());
        for (id, sample) in zone_ids().zip(&placed) {
            let fallback = name!("Zone").numbered(usize::from(id.get()));
            let name = unique_name(sample.sample.name, fallback, &mut names);
            let mut zone = Zone::from_sample(name, sample.sample, sample.root)?;
            if let Ok(at) = roots.binary_search(&sample.root) {
                if !sample.keyed {
                    // Each root takes the keys out to halfway toward its neighbours.
                    let halfway = |a: u8, b: u8| ((u16::from(a) + u16::from(b)) / 2) as u8;
                    let low = match at.checked_sub(1) {
                        Some(below) => halfway(roots[below], sample.root) + 1,
                        None => 0,
                    };
                    let high = match roots.get(at + 1) {
                        Some(&above) => halfway(sample.root, above),
                        None => TOP_KEY,
                    };
                    zone.set_keys(KeyRange::nearest(sample.root).with_low(low).with_high(high));
                }
            }
            zones.push((id, zone));
        }
        // A zone for each sample taken, of which there is one and no more than an
        // instrument has, each with the next identity.
        Ok(Instrument::at_rest(None, zones))
    }

    /// A kit cut from one sample: a pad for each of the slices where `source` plays,
    /// on the keys from C2 up, each playing its slice once at the pitch it was
    /// recorded, all in `choke_group` if one is given. The kit is called after
    /// `source_name`. A sampler marks at most as many slices as a kit has pads.
    pub fn from_slices(
        source_name: &str,
        source: &SamplerModule,
        frames: usize,
        choke_group: Option<ChokeGroup>,
    ) -> Result<Self, Refused> {
        let Some(path) = source.path.as_ref().filter(|_| frames > 0) else {
            return Err(Refused::NoSample);
        };
        let mut names: Vec<PartName> = Vec::new();
        let mut zones = Vec::new();
        for (at, (id, slice)) in zone_ids().zip(source.visible_markers(frames)).enumerate() {
            let SliceMarker {
                start_frame,
                end_frame,
                label,
                ..
            } = slice;
            let numbered = PartName::salvaged(&format!("Slice {:02}", at + 1));
            let name = unique_name(
                label.unwrap_or(""),
                numbered.unwrap_or(name!("Slice")),
                &mut names,
            );
            let key = pad_key(at);
            let mut zone = Zone::sample_player(name);
            zone.set_keys(KeyRange::nearest(key));
            zone.move_root(key);
            zone.set_choke_group(choke_group);
            zone.set_voice(
                zone.playing()
                    .voice()
                    .with_pitch_tracking(PitchTracking::Fixed),
            );
            let mut pad = SamplerModule {
                path: Some(path.clone()),
                ..SamplerModule::default()
            };
            pad.params.root_midi = key;
            pad.params.coarse_semitones = source.params.coarse_semitones;
            pad.params.fine_cents = source.params.fine_cents;
            pad.params.level = source.params.level;
            pad.params.sample_start = start_frame;
            pad.params.sample_end = end_frame;
            pad.params.loop_mode = SampleLoopMode::Off;
            pad.params.loop_start = start_frame;
            pad.params.loop_end = end_frame;
            pad.params.one_shot = true;
            zone.graph_mut()
                .set_settings(Graph::SAMPLER, ModuleKind::Sampler(pad))?;
            zones.push((id, zone));
        }
        if zones.is_empty() {
            return Err(Refused::NoSlices);
        }
        let kit_name = Name::<60>::salvaged(source_name)
            .and_then(|source| KitName::salvaged(&format!("{source} Kit")))
            .unwrap_or(name!("Sliced Kit"));
        // A zone for each slice, of which a sampler marks no more than a kit has pads,
        // each with the next identity.
        Ok(Instrument::at_rest(Some(kit_name), zones))
    }
}

/// The identities of the zones of an instrument made here, from the first.
fn zone_ids() -> impl Iterator<Item = ZoneId> {
    std::iter::successors(Some(ZoneId::FIRST), |id| id.next()).take(MAX_ZONES)
}

/// The key of the pad at a place among a kit's pads, no higher than the top key.
fn pad_key(at: usize) -> u8 {
    (usize::from(FIRST_PAD) + at).min(usize::from(TOP_KEY)) as u8
}

/// What a zone made from `raw` is called: the name the text gives, or `fallback` when it
/// gives none, numbered if a zone already goes by it.
fn unique_name(raw: &str, fallback: PartName, used: &mut Vec<PartName>) -> PartName {
    let base = PartName::salvaged(raw).unwrap_or(fallback);
    let mut name = base.clone();
    let mut number = 2;
    while used.iter().any(|taken| taken.eq_ignore_ascii_case(&name)) {
        name = base.numbered(number);
        number += 1;
    }
    used.push(name.clone());
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instrument::modules::Malformed;
    use crate::instrument::{Module, VoiceSettings};
    use crate::sample::{SampleMetadata, SampleSlice, Tuning};
    use cadence_dsp::sampler_voice::SampleFrames;
    use cadence_id::id;

    /// A second of silence whose file states this.
    fn decoded(stated: SampleMetadata) -> SampleData {
        let silence = vec![0.0; 48_000].into_boxed_slice();
        let audio = SampleFrames::new(48_000, silence, None).unwrap();
        SampleData::new(audio, stated).unwrap()
    }

    /// A sample whose file states the key it was recorded at.
    fn stated(root: u8) -> SampleData {
        decoded(SampleMetadata {
            tuning: Tuning::nearest(MidiNote::new(root), 0.0),
            ..SampleMetadata::default()
        })
    }

    /// A sample whose file states nothing.
    fn silent() -> SampleData {
        decoded(SampleMetadata::default())
    }

    fn sample<'a>(name: &'a str, path: &'a str, data: &'a SampleData) -> Sample<'a> {
        Sample { name, path, data }
    }

    fn sampler_root(zone: &Zone, module: ModuleId) -> u8 {
        zone.graph().sampler(module).unwrap().params.root_midi
    }

    #[test]
    fn a_samples_pitch_is_what_its_file_states_or_else_what_its_name_spells() {
        let silent = silent();
        assert_eq!(sample("Strings C3", "a.wav", &stated(72)).pitch(), Some(72));
        assert_eq!(sample("Strings C3", "a.wav", &silent).pitch(), Some(48));
        assert_eq!(
            sample("Strings", "strings_c4.wav", &silent).pitch(),
            Some(60)
        );
        assert_eq!(
            sample("Strings C3", "strings_c4.wav", &silent).pitch(),
            Some(48)
        );
        assert_eq!(sample("Strings", "strings.wav", &silent).pitch(), None);
    }

    #[test]
    fn a_zone_follows_the_sample_in_its_first_sampler() {
        let meta = decoded(SampleMetadata {
            tuning: Tuning::nearest(MidiNote::new(48), 0.0),
            keys: KeyRange::new(40, 52),
            velocities: MidiVelocities::new(1, 64),
            ..SampleMetadata::default()
        });
        let mut zone = Zone::sample_player(name!("Strings"));
        assert_eq!(
            zone.load_sample(Graph::SAMPLER, &sample("Strings", "s.wav", &meta)),
            Ok(())
        );
        assert_eq!(
            (
                zone.playing().root_midi(),
                sampler_root(&zone, Graph::SAMPLER)
            ),
            (48, 48)
        );
        assert_eq!(zone.keys(), KeyRange::new(40, 52).unwrap());
        assert_eq!(
            zone.velocities(),
            VelocityRange::new(0.0, 64.5 / 127.0).unwrap()
        );
        assert!(zone.matches(48, 64.0 / 127.0) && !zone.matches(48, 65.0 / 127.0));
        let loaded = zone.graph().sampler(Graph::SAMPLER).unwrap();
        assert_eq!(loaded.path.as_deref(), Some("s.wav"));
        assert_eq!(
            (loaded.params.sample_start, loaded.params.sample_end),
            (0, 48_000)
        );
        assert!(loaded.params.one_shot);

        // A sample of no pitch is rooted where the zone is, and one whose file states
        // no keys leaves the zone on the keys it has.
        let unstated = silent();
        assert_eq!(
            zone.load_sample(Graph::SAMPLER, &sample("Noise", "noise.wav", &unstated)),
            Ok(())
        );
        assert_eq!(
            (
                zone.playing().root_midi(),
                sampler_root(&zone, Graph::SAMPLER)
            ),
            (48, 48)
        );
        assert_eq!(zone.keys(), KeyRange::new(40, 52).unwrap());

        let made = Zone::from_sample(name!("Pad"), &sample("Pad", "pad.wav", &stated(62)), 36);
        let made = made.unwrap();
        assert_eq!(
            (made.playing().root_midi(), made.keys()),
            (62, KeyRange::only(62).unwrap())
        );
        let unpitched = silent();
        let made = Zone::from_sample(name!("Hit"), &sample("Hit", "hit.wav", &unpitched), 36);
        let made = made.unwrap();
        assert_eq!(
            (made.playing().root_midi(), made.keys()),
            (36, KeyRange::only(36).unwrap())
        );
        assert_eq!(sampler_root(&made, Graph::SAMPLER), 36);
    }

    #[test]
    fn a_zone_following_a_sample_goes_as_far_as_its_other_samplers_can() {
        // The sampler that takes the sample had a root of its own, twelve keys above
        // the zone's. It is the sample's root it has afterwards, so it holds the zone
        // back from nothing.
        let mut zone = Zone::sample_player(name!("Bells"));
        let mut high = zone.graph().sampler(Graph::SAMPLER).unwrap().clone();
        high.params.root_midi = 72;
        let high = ModuleKind::Sampler(high);
        assert!(zone.graph_mut().set_settings(Graph::SAMPLER, high).is_ok());
        assert_eq!(
            (
                zone.playing().root_midi(),
                sampler_root(&zone, Graph::SAMPLER)
            ),
            (60, 72)
        );
        let top = stated(120);
        let top = sample("Top", "top.wav", &top);
        assert_eq!(zone.load_sample(Graph::SAMPLER, &top), Ok(()));
        assert_eq!(
            (
                zone.playing().root_midi(),
                sampler_root(&zone, Graph::SAMPLER)
            ),
            (120, 120)
        );

        // A second sampler with no sample follows the zone, and stops it where its own
        // root would pass the top key.
        let layer = id!(ModuleId(3));
        let mut zone = Zone::sample_player(name!("Layers"));
        let mut above = SamplerModule::default();
        above.params.root_midi = 100;
        let above = Module::new(layer, name!("Layer"), ModuleKind::Sampler(above));
        assert_eq!(zone.graph_mut().add_module(above), Ok(()));
        assert_eq!(zone.load_sample(Graph::SAMPLER, &top), Ok(()));
        assert_eq!(zone.playing().root_midi(), 87);
        assert_eq!(
            (
                sampler_root(&zone, Graph::SAMPLER),
                sampler_root(&zone, layer)
            ),
            (120, 127)
        );
    }

    #[test]
    fn a_zone_does_not_follow_a_sample_in_any_other_sampler() {
        let layer = id!(ModuleId(3));
        let mut zone = Zone::sample_player(name!("Layers"));
        let second = Module::new(
            layer,
            name!("Layer"),
            ModuleKind::Sampler(SamplerModule::default()),
        );
        assert_eq!(zone.graph_mut().add_module(second), Ok(()));
        zone.move_root(50);
        assert_eq!(
            (
                sampler_root(&zone, Graph::SAMPLER),
                sampler_root(&zone, layer)
            ),
            (50, 50)
        );

        assert_eq!(
            zone.load_sample(layer, &sample("Top", "top.wav", &stated(72))),
            Ok(())
        );
        assert_eq!(zone.playing().root_midi(), 50);
        assert_eq!(
            (
                sampler_root(&zone, Graph::SAMPLER),
                sampler_root(&zone, layer)
            ),
            (50, 72)
        );
        // Nor the first, once another holds a sample.
        let low = stated(40);
        let low = sample("Low", "low.wav", &low);
        assert_eq!(zone.load_sample(Graph::SAMPLER, &low), Ok(()));
        assert_eq!(zone.playing().root_midi(), 50);
        assert_eq!(
            (
                sampler_root(&zone, Graph::SAMPLER),
                sampler_root(&zone, layer)
            ),
            (40, 72)
        );
    }

    #[test]
    fn a_sample_goes_into_a_sampler_that_is_there_and_takes_it() {
        let mut zone = Zone::sample_player(name!("Pad"));
        let whole = zone.clone();
        let meta = stated(72);
        assert_eq!(
            zone.load_sample(id!(ModuleId(9)), &sample("Pad", "pad.wav", &meta)),
            Err(graph::Refused::NoModule(id!(ModuleId(9))))
        );
        assert_eq!(
            zone.load_sample(Graph::OUT, &sample("Pad", "pad.wav", &meta)),
            Err(graph::Refused::OtherKind {
                module: Graph::OUT,
                is: ModuleKindTag::Out,
                offered: ModuleKindTag::Sampler,
            })
        );
        assert_eq!(
            zone.load_sample(Graph::SAMPLER, &sample("Pad", " ", &meta)),
            Err(graph::Refused::Malformed(Graph::SAMPLER, Malformed::Path))
        );
        assert_eq!(zone, whole);
        assert_eq!(
            Zone::from_sample(name!("Pad"), &sample("Pad", "", &meta), 60),
            Err(graph::Refused::Malformed(Graph::SAMPLER, Malformed::Path))
        );
    }

    #[test]
    fn pitched_samples_split_the_keys_between_their_roots() {
        let silent = silent();
        let keyed = decoded(SampleMetadata {
            tuning: Tuning::nearest(MidiNote::new(105), 0.0),
            keys: KeyRange::new(100, 110),
            ..SampleMetadata::default()
        });
        let samples = [
            sample("Strings C5", "strings_c5.wav", &silent),
            sample("Strings C3", "strings_c3.wav", &silent),
            sample("Bell", "bell.wav", &keyed),
            sample("Strings C4", "strings_c4.wav", &silent),
        ];
        let rack = Instrument::from_samples(&samples).unwrap();
        let laid_out: Vec<_> = rack
            .zones()
            .iter()
            .map(|(id, zone)| {
                let keys = zone.keys();
                (
                    id.get(),
                    zone.name().as_str(),
                    zone.playing().root_midi(),
                    keys.low(),
                    keys.high(),
                )
            })
            .collect();
        assert_eq!(
            laid_out,
            [
                (1, "Strings C3", 48, 0, 54),
                (2, "Strings C4", 60, 55, 66),
                (3, "Strings C5", 72, 67, 127),
                (4, "Bell", 105, 100, 110),
            ]
        );
        assert_eq!(rack.samplers().count(), 4);
        assert_eq!(
            Instrument::new(None, rack.zones().to_vec()),
            Ok(rack.clone())
        );
        assert!(!rack.is_kit());
        assert_eq!(rack.kit_name(), None);
        assert!(rack.panel_pins().is_empty());
    }

    #[test]
    fn samples_of_no_pitch_are_laid_out_as_pads() {
        let silent = silent();
        let samples = [
            sample("Kick", "kick.wav", &silent),
            sample("Kick", "kick_b.wav", &silent),
            sample("", "", &silent),
            sample("kick", "kick_c.wav", &silent),
        ];
        // A sampler takes no file without a name.
        assert_eq!(
            Instrument::from_samples(&samples),
            Err(Refused::Sampler(graph::Refused::Malformed(
                Graph::SAMPLER,
                Malformed::Path
            )))
        );
        let samples = [
            samples[0],
            samples[1],
            sample("", "hit.wav", &silent),
            samples[3],
        ];
        let rack = Instrument::from_samples(&samples).unwrap();
        let pads: Vec<_> = rack
            .zones()
            .iter()
            .map(|(_, zone)| {
                (
                    zone.name().as_str(),
                    zone.playing().root_midi(),
                    zone.keys(),
                )
            })
            .collect();
        let key = |key| KeyRange::only(key).unwrap();
        assert_eq!(
            pads,
            [
                ("Kick", 36, key(36)),
                ("Kick 2", 37, key(37)),
                ("Zone 3", 38, key(38)),
                ("kick 3", 39, key(39)),
            ]
        );
        assert!(rack.is_kit());

        // Among pitched samples, the others take roots from middle C up.
        let mixed = [
            samples[0],
            sample("Bass A1", "bass.wav", &silent),
            samples[1],
        ];
        let rack = Instrument::from_samples(&mixed).unwrap();
        let roots: Vec<_> = rack
            .zones()
            .iter()
            .map(|(_, zone)| zone.playing().root_midi())
            .collect();
        assert_eq!(roots, [33, 60, 61]);
        assert_eq!(Instrument::from_samples(&[]), Err(Refused::NoSamples));
    }

    #[test]
    fn one_sample_of_no_pitch_is_played_by_pitch_on_every_key() {
        let silent = silent();
        let rack = Instrument::from_samples(&[sample("Hit", "hit.wav", &silent)]).unwrap();
        assert_eq!(rack.zones().len(), 1);
        let (_, zone) = rack.first();
        assert_eq!(
            (zone.playing().root_midi(), zone.keys()),
            (60, KeyRange::ALL)
        );
        assert_eq!(sampler_root(zone, Graph::SAMPLER), 60);
        let chromatic = zone.playing().voice().pitch_tracking;
        assert_eq!(chromatic, PitchTracking::Chromatic);
        assert!(!rack.is_kit());

        // Two make a kit, a pad each.
        let two = [
            sample("Hit", "hit.wav", &silent),
            sample("Tok", "tok.wav", &silent),
        ];
        let kit = Instrument::from_samples(&two).unwrap();
        let pads: Vec<_> = kit.zones().iter().map(|(_, zone)| zone.keys()).collect();
        let key = |key| KeyRange::only(key).unwrap();
        assert_eq!(pads, [key(FIRST_PAD), key(FIRST_PAD + 1)]);
        assert!(kit.is_kit());
    }

    #[test]
    fn a_sample_of_no_pitch_among_pitched_ones_is_rooted_where_no_other_is() {
        let silent = silent();
        let samples = [
            sample("Piano C4", "piano_c4.wav", &silent),
            sample("Noise", "noise.wav", &silent),
            sample("Piano C#4", "piano_cs4.wav", &silent),
            sample("Air", "air.wav", &silent),
            sample("Piano C5", "piano_c5.wav", &silent),
        ];
        let rack = Instrument::from_samples(&samples).unwrap();
        let laid_out: Vec<_> = rack
            .zones()
            .iter()
            .map(|(_, zone)| {
                let keys = zone.keys();
                (
                    zone.name().as_str(),
                    zone.playing().root_midi(),
                    keys.low(),
                    keys.high(),
                )
            })
            .collect();
        assert_eq!(
            laid_out,
            [
                ("Piano C4", 60, 0, 60),
                ("Piano C#4", 61, 61, 61),
                ("Noise", 62, 62, 62),
                ("Air", 63, 63, 67),
                ("Piano C5", 72, 68, 127),
            ]
        );
        // So no key sounds two of them.
        for key in 0..=TOP_KEY {
            let sounding = rack
                .zones()
                .iter()
                .filter(|(_, zone)| zone.matches(key, 0.8));
            assert_eq!(sounding.count(), 1, "key {key}");
        }
        assert!(!rack.is_kit());
    }

    #[test]
    fn of_more_samples_than_zones_the_pitched_are_taken_evenly() {
        let silent = silent();
        let tones: Vec<SampleData> = (0..100).map(stated).collect();
        let pitched: Vec<Sample<'_>> = tones
            .iter()
            .map(|tone| sample("Tone", "t.wav", tone))
            .collect();
        let rack = Instrument::from_samples(&pitched).unwrap();
        let roots: Vec<_> = rack
            .zones()
            .iter()
            .map(|(_, zone)| zone.playing().root_midi())
            .collect();
        assert_eq!(roots.len(), MAX_ZONES);
        assert_eq!(
            Instrument::new(None, rack.zones().to_vec()),
            Ok(rack.clone())
        );
        assert_eq!((roots[0], roots[MAX_ZONES - 1]), (0, 99));
        let even = 99 / (MAX_ZONES as u8 - 1);
        let gaps = roots.windows(2).map(|pair| pair[1] - pair[0]);
        assert!(gaps.into_iter().all(|gap| gap == even || gap == even + 1));

        let unpitched: Vec<Sample<'_>> =
            (0..100).map(|_| sample("Hit", "h.wav", &silent)).collect();
        let rack = Instrument::from_samples(&unpitched).unwrap();
        assert_eq!(
            Instrument::new(None, rack.zones().to_vec()),
            Ok(rack.clone())
        );
        assert_eq!(rack.zones().len(), MAX_ZONES);
        assert_eq!(rack.lowest_key(), FIRST_PAD);
    }

    #[test]
    fn of_more_samples_than_zones_those_with_a_pitch_are_taken_first_and_each_has_its_key() {
        let silent = silent();
        let tone = stated(64);
        let mut mixed: Vec<Sample<'_>> =
            (0..200).map(|_| sample("Hit", "h.wav", &silent)).collect();
        mixed.insert(150, sample("Tone", "t.wav", &tone));
        let rack = Instrument::from_samples(&mixed).unwrap();
        assert_eq!(
            Instrument::new(None, rack.zones().to_vec()),
            Ok(rack.clone())
        );
        let mut roots: Vec<_> = rack
            .zones()
            .iter()
            .map(|(_, zone)| zone.playing().root_midi())
            .collect();
        assert_eq!(roots.len(), MAX_ZONES);
        assert!(roots.contains(&64), "the one sample with a pitch is taken");
        roots.dedup();
        assert_eq!(roots.len(), MAX_ZONES, "no two are rooted at one key");
        // Those of no pitch go up from middle C, around the key that is taken.
        assert_eq!(
            (roots[0], roots[MAX_ZONES - 1]),
            (60, 60 + MAX_ZONES as u8 - 1)
        );
        for key in 0..=TOP_KEY {
            let sounding = rack
                .zones()
                .iter()
                .filter(|(_, zone)| zone.matches(key, 0.8));
            assert_eq!(sounding.count(), 1, "key {key}");
        }
    }

    #[test]
    fn a_sliced_sample_becomes_a_kit_with_a_pad_for_each_slice() {
        let slice = |frame, label: &str| SampleSlice {
            frame,
            label: crate::sample::SliceLabel::salvaged(label),
        };
        let mut source = SamplerModule {
            path: Some("breaks/amen.wav".into()),
            slices: [slice(0, "Kick"), slice(1_000, ""), slice(2_000, "kick")]
                .into_iter()
                .collect(),
            ..SamplerModule::default()
        };
        source.params.coarse_semitones = -2;
        source.params.level = 0.5;
        let hats = ChokeGroup::new(2);
        let kit = Instrument::from_slices("Amen\nBreak", &source, 4_000, hats).unwrap();
        assert_eq!(
            kit.kit_name().map(|name| name.as_str()),
            Some("Amen Break Kit")
        );
        assert!(kit.is_kit());
        assert_eq!(
            Instrument::new(kit.kit_name().cloned(), kit.zones().to_vec()),
            Ok(kit.clone())
        );

        let fixed = VoiceSettings::default().with_pitch_tracking(PitchTracking::Fixed);
        let pads: Vec<_> = kit
            .zones()
            .iter()
            .map(|(id, zone)| {
                assert_eq!((zone.choke_group(), zone.playing().voice()), (hats, fixed));
                let pad = zone.graph().sampler(Graph::SAMPLER).unwrap();
                assert_eq!(pad.path, source.path);
                assert_eq!((pad.params.coarse_semitones, pad.params.level), (-2, 0.5));
                assert_eq!(pad.params.loop_mode, SampleLoopMode::Off);
                assert!(pad.params.one_shot && pad.slices.is_empty());
                assert_eq!(pad.params.root_midi, zone.playing().root_midi());
                assert_eq!(
                    zone.keys(),
                    KeyRange::only(zone.playing().root_midi()).unwrap()
                );
                (
                    id.get(),
                    zone.name().as_str(),
                    zone.playing().root_midi(),
                    pad.params.sample_start,
                    pad.params.sample_end,
                )
            })
            .collect();
        assert_eq!(
            pads,
            [
                (1, "Kick", 36, 0, 1_000),
                (2, "Slice 02", 37, 1_000, 2_000),
                (3, "kick 2", 38, 2_000, 4_000),
            ]
        );

        let nameless = Instrument::from_slices(" ", &source, 4_000, None).unwrap();
        assert_eq!(
            nameless.kit_name().map(|name| name.as_str()),
            Some("Sliced Kit")
        );
        assert_eq!(nameless.first().1.choke_group(), None);

        assert_eq!(
            Instrument::from_slices("Amen", &source, 0, None),
            Err(Refused::NoSample)
        );
        let unloaded = SamplerModule {
            path: None,
            ..source.clone()
        };
        assert_eq!(
            Instrument::from_slices("Amen", &unloaded, 4_000, None),
            Err(Refused::NoSample)
        );
        let unsliced = SamplerModule {
            slices: crate::sample::Slices::default(),
            ..source
        };
        assert_eq!(
            Instrument::from_slices("Amen", &unsliced, 4_000, None),
            Err(Refused::NoSlices)
        );
    }

    #[test]
    fn a_kit_cut_from_a_sample_has_a_pad_for_every_slice_the_sample_holds() {
        let marked = MAX_ZONES + 8;
        let slices: crate::sample::Slices = (0..marked)
            .map(|at| SampleSlice {
                frame: at * 100,
                label: None,
            })
            .collect();
        assert_eq!(slices.len(), MAX_ZONES);
        let source = SamplerModule {
            path: Some("loop.wav".into()),
            slices,
            ..SamplerModule::default()
        };
        let kit = Instrument::from_slices("Loop", &source, marked * 100, None).unwrap();
        assert_eq!(kit.zones().len(), MAX_ZONES);
        let last = FIRST_PAD + (MAX_ZONES - 1) as u8;
        assert_eq!(
            kit.zones()[MAX_ZONES - 1].1.keys(),
            KeyRange::only(last).unwrap()
        );
    }
}
