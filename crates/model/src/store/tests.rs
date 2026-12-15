use super::*;
use crate::project::Edit;
use crate::song;
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_id::{RackId, ZoneId};
use cadence_notation::name;
use cadence_sound::filter_grooves::{FilterGroove, GrooveSlot};
use cadence_sound::instrument::{Graph, Instrument, ModuleKind, Zone};
use cadence_sound::mixer::{self, Rack};
use cadence_sound::sample::SampleMetadata;
use std::cell::RefCell;
use std::path::PathBuf;

/// Songs, banks and samples kept nowhere but here, and every file that was asked for.
#[derive(Default)]
struct Memory {
    projects: Vec<(PathBuf, Project)>,
    banks: Vec<(&'static str, GrooveBank)>,
    samples: Vec<(&'static str, Arc<SampleData>)>,
    asked: RefCell<Vec<String>>,
}

impl SongStore for Memory {
    fn load(&self, path: &Path) -> Result<Project, StoreError> {
        let kept = self.projects.iter().find(|(at, _)| at == path);
        kept.map(|(_, project)| project.clone())
            .ok_or(StoreError::Missing)
    }

    fn save(&self, _: &Path, _: &Project) -> Result<(), StoreError> {
        Err(StoreError::Io(io::ErrorKind::ReadOnlyFilesystem))
    }

    fn groove_bank(
        &self,
        _: Option<&Path>,
        named: &GrooveBankRef,
    ) -> Result<GrooveBank, StoreError> {
        self.asked.borrow_mut().push(named.path().to_owned());
        let kept = self.banks.iter().find(|(at, _)| *at == named.path());
        kept.map(|(_, bank)| bank.clone())
            .ok_or(StoreError::Missing)
    }

    fn sample(
        &self,
        _: Option<&Path>,
        named: &str,
    ) -> Result<Arc<SampleData>, StoreError<Undecoded>> {
        self.asked.borrow_mut().push(named.to_owned());
        if named.ends_with(".txt") {
            return Err(StoreError::Malformed(Undecoded::NoAudio));
        }
        let kept = self.samples.iter().find(|(at, _)| *at == named);
        kept.map(|(_, sample)| Arc::clone(sample))
            .ok_or(StoreError::Missing)
    }
}

const KIT: RackId = RackId::new(20).unwrap();

fn sample(frames: usize) -> Arc<SampleData> {
    let audio = SampleFrames::new(48_000, vec![0.25; frames].into_boxed_slice(), None);
    Arc::new(SampleData::new(audio.unwrap(), SampleMetadata::default()).unwrap())
}

fn bank() -> GrooveBank {
    let mut bank = GrooveBank::empty();
    bank.put(FilterGroove::neutral(GrooveSlot::new(3).unwrap()));
    bank
}

/// The built-in sketch with a kit of one zone for each file, and the bank it names.
fn song(files: &[&str], names_bank: bool) -> Project {
    let zone = |file: &str| {
        let player = Graph::sample_player();
        let mut modules = player.modules().to_vec();
        for module in &mut modules {
            if let ModuleKind::Sampler(sampler) = &mut module.kind {
                sampler.path = Some(file.to_owned());
            }
        }
        let graph = Graph::new(modules, player.cables().to_vec()).unwrap();
        Zone::new(name!("Hit"), graph)
    };
    let zones = files.iter().zip(1..).map(|(file, number)| {
        let id = ZoneId::new(number).unwrap();
        (id, zone(file))
    });
    let kit = Instrument::new(None, zones.collect()).unwrap();
    let kit = Rack::playing(KIT, name!("Kit"), kit);
    let named = GrooveBankRef::new("presets/grooves.json", bank().fingerprint()).unwrap();
    let mut edits: Vec<Edit> = vec![mixer::Edit::AddRack(kit).into()];
    if names_bank {
        edits.push(song::Edit::GrooveBank(Some(named)).into());
    }
    Project::sketch().edited(edits).unwrap()
}

/// Which sampler plays in a zone of the kit.
fn sampler(project: &Project, zone: u16) -> ModuleSampleKey {
    let zone = ZoneId::new(zone).unwrap();
    let mut sampled = project.mixer().sampled();
    let (sampler, _) = sampled.find(|(sampler, _)| sampler.zone == zone).unwrap();
    sampler
}

#[test]
fn a_song_opens_with_the_bank_and_the_samples_it_names() {
    let path = Path::new("songs/one.json");
    let project = song(&["kick.wav", "snare.wav", "kick.wav"], true);
    let (kick, snare) = (sample(10), sample(20));
    let store = Memory {
        projects: vec![(path.to_owned(), project.clone())],
        banks: vec![("presets/grooves.json", bank())],
        samples: vec![
            ("kick.wav", Arc::clone(&kick)),
            ("snare.wav", Arc::clone(&snare)),
        ],
        ..Memory::default()
    };

    let kept = store.open(path).unwrap();
    assert_eq!(kept.project, project);
    assert_eq!(kept.grooves, bank());
    assert_eq!(kept.unread, []);
    let samplers: Vec<_> = kept.samples.iter().map(|(sampler, _)| *sampler).collect();
    assert_eq!(samplers, [1, 2, 3].map(|zone| sampler(&project, zone)));
    let held = |at: usize, sample: &Arc<SampleData>| Arc::ptr_eq(&kept.samples[at].1, sample);
    assert!(held(0, &kick) && held(1, &snare) && held(2, &kick));
    // A file two samplers name was asked for once.
    assert_eq!(
        *store.asked.borrow(),
        ["presets/grooves.json", "kick.wav", "snare.wav"]
    );
}

#[test]
fn what_a_song_names_and_is_not_read_is_said_and_the_song_opens_without_it() {
    let path = Path::new("songs/one.json");
    let project = song(&["kick.wav", "gone.wav", "notes.txt", "gone.wav"], true);
    let store = Memory {
        projects: vec![(path.to_owned(), project.clone())],
        samples: vec![("kick.wav", sample(10))],
        ..Memory::default()
    };

    let kept = store.open(path).unwrap();
    assert_eq!(kept.project, project);
    assert_eq!(kept.grooves, GrooveBank::empty());
    let samplers: Vec<_> = kept.samples.iter().map(|(sampler, _)| *sampler).collect();
    assert_eq!(samplers, [sampler(&project, 1)]);
    let missing = |zone| Unread::Sample {
        sampler: sampler(&project, zone),
        why: StoreError::Missing,
    };
    let not_audio = Unread::Sample {
        sampler: sampler(&project, 3),
        why: StoreError::Malformed(Undecoded::NoAudio),
    };
    assert_eq!(
        kept.unread,
        [
            Unread::GrooveBank(StoreError::Missing),
            missing(2),
            not_audio,
            missing(4)
        ]
    );
}

#[test]
fn a_song_that_names_nothing_opens_with_an_empty_bank_and_one_not_kept_does_not_open() {
    let path = Path::new("songs/one.json");
    let store = Memory {
        projects: vec![(path.to_owned(), Project::sketch())],
        banks: vec![("presets/grooves.json", bank())],
        ..Memory::default()
    };
    let kept = store.open(path).unwrap();
    assert_eq!(kept.grooves, GrooveBank::empty());
    assert!(kept.samples.is_empty() && kept.unread.is_empty());
    assert!(store.asked.borrow().is_empty());

    let nowhere = store.open(Path::new("songs/two.json"));
    assert_eq!(nowhere.map(|kept| kept.project), Err(StoreError::Missing));
}

#[test]
fn a_song_opens_with_its_bank_changed_since_it_was_kept_and_says_so() {
    let path = Path::new("songs/one.json");
    let project = song(&["kick.wav"], true);
    let mut changed = bank();
    changed.put(FilterGroove::neutral(GrooveSlot::new(4).unwrap()));
    let store = Memory {
        projects: vec![(path.to_owned(), project)],
        banks: vec![("presets/grooves.json", changed.clone())],
        samples: vec![("kick.wav", sample(10))],
        ..Memory::default()
    };
    let kept = store.open(path).unwrap();
    assert_eq!(kept.grooves, changed);
    let said = Unread::GrooveBankChanged {
        named: bank().fingerprint(),
        found: changed.fingerprint(),
    };
    assert_eq!(kept.unread, [said]);
}
