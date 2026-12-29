//! Short, editable factory scores shared by listening sessions and headroom tests.
use anyhow::{ensure, Result};
use cadence_app::{workflow::SoundChoice, Action, App, PlacedSound};
use cadence_core::store::Destination;
use cadence_core::{
    assets::load_project_samples,
    domain::{BarCount, Bpm, SongName},
    material::{PhaseMode, Project},
    music::{ChordTone, NoteEvent, Pitch},
    presets::PresetCatalog,
    rack::drum_midi::{BD, CH, CP},
    runtime::SampleBank,
    sampler::SampleLibrary,
    score::ScoreWindow,
};
use std::path::{Path, PathBuf};

pub struct Library {
    root: PathBuf,
    presets: PresetCatalog,
    samples: SampleLibrary,
}

impl Library {
    pub fn open(root: &Path) -> Result<Self> {
        let presets = cadence_formats::presets::discover_from_roots(&[root.join("presets")]);
        ensure!(
            presets.warnings().is_empty(),
            "Invalid presets: {:?}",
            presets.warnings()
        );
        let samples = SampleLibrary::from_prefixed_roots(
            &[(Some("factory-samples"), root.join("factory-samples"))],
            None,
            false,
        );
        Ok(Self {
            root: root.to_owned(),
            presets,
            samples,
        })
    }

    pub fn prepare(
        &mut self,
        song: &Project,
        bundle: Option<&Path>,
    ) -> Result<(ScoreWindow, SampleBank)> {
        let score = song.compile()?;
        let assets = load_project_samples(&score, &mut self.samples);
        assets.ensure_ready()?;
        if let Some(target) = bundle {
            let saved = cadence_formats::bundle::save_portable_bundle(
                song,
                &Default::default(),
                &self.root,
                &self.samples,
                &Default::default(),
                &Destination::unused(target),
            )?;
            ensure!(
                saved.missing_samples.is_empty(),
                "Incomplete audition bundle: {:?}",
                saved.missing_samples
            );
        }
        Ok((score, assets.bank))
    }

    pub fn project(&self, title: &str, parts: &[Part]) -> Result<Project> {
        let mut song = Project::empty();
        song.title = SongName::parse(title)?;
        song.bpm = Bpm::new(124.0)?;
        song.bars = BarCount::new(2)?;
        let mut app = App::new_in_memory(song, "audition.json".into())?;
        app.set_preset_catalog(self.presets.clone());
        for part in parts {
            app.apply(Action::PlacedLane {
                name: part.name.into(),
                sound: PlacedSound::New(SoundChoice::Preset(part.preset.into())),
                length_steps: part.period,
                events: part.notes.clone(),
                start_step: 0,
                duration_steps: None,
                phase: PhaseMode::Song,
                voice: Default::default(),
            })?;
        }
        Ok(app.project().clone())
    }
}

pub struct Part<'a> {
    pub preset: &'a str,
    pub name: &'static str,
    pub period: u32,
    pub notes: Vec<NoteEvent>,
}

pub fn chord(step: u32, root: u8, upper: &[u8]) -> NoteEvent {
    let mut note = NoteEvent::midi(step, root);
    note.chord = upper
        .iter()
        .map(|&key| ChordTone {
            pitch: Pitch::Midi(key),
            velocity: note.velocity,
            gate: note.gate,
        })
        .collect();
    note
}

#[derive(Clone, Copy)]
pub enum Voicing {
    Triad,
    Seventh,
}

impl Voicing {
    pub const ALL: [Self; 2] = [Self::Triad, Self::Seventh];

    pub fn name(self) -> &'static str {
        match self {
            Self::Triad => "triad",
            Self::Seventh => "seventh",
        }
    }

    /// Coincident attacks stress the summing bus. Keep the rhythm identical for both kits.
    pub fn parts(self, kit: &str) -> [Part<'_>; 3] {
        let upper: &[u8] = match self {
            Self::Triad => &[65, 69],
            Self::Seventh => &[65, 69, 72],
        };
        let mut drums = Vec::new();
        for step in [0, 4, 8, 12] {
            drums.push(NoteEvent::midi(step, BD));
            if matches!(step, 4 | 12) {
                drums.push(NoteEvent::midi(step, CP));
            }
            drums.push(NoteEvent::midi(step + 2, CH));
        }
        let bass = [(0, 38), (3, 38), (6, 45), (8, 38), (11, 50), (14, 45)]
            .into_iter()
            .map(|(at, key)| NoteEvent::midi(at, key))
            .collect();
        let chords = [0, 4, 8, 12].map(|at| chord(at, 62, upper)).into();
        [
            Part {
                preset: kit,
                name: "Backbeat",
                period: 16,
                notes: drums,
            },
            Part {
                preset: "acid-303",
                name: "Octaves",
                period: 16,
                notes: bass,
            },
            Part {
                preset: "pluck",
                name: "On the beat",
                period: 16,
                notes: chords,
            },
        ]
    }
}
