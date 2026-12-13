//! Bake each source through Cadence's ordinary kit exporter. Only staged copies
//! and their generated media participate in rendering and playback.
use super::{
    catalog::{location, Catalog},
    Recipe, SAMPLE_RATE,
};
use anyhow::{ensure, Context, Result};
use cadence::host::{render_kit, KitRenderOptions, KitRenderSummary};
use cadence_core::{
    assets::{ensure_samples_ready, load_project_samples},
    domain::Velocity,
    material::{Lane, Node, NodeBody, Placement, Project},
    mixer::{Rack, RackRef},
    music::NoteEvent,
    rack::RackPatch,
    sampler::{load_sample_file, SampleLibrary},
    store::{self, MAX_PROJECT_BYTES},
};
use cadence_engine::audio::render_schedule_pcm;
use cadence_formats::{
    presets::{load_preset, save_preset},
    project::parse_document_json,
};
use std::path::{Path, PathBuf};

impl Recipe {
    pub(super) fn samples(self) -> PathBuf {
        Path::new("factory-samples").join(self.slug)
    }

    pub(super) fn source(self) -> PathBuf {
        Path::new("factory-sources")
            .join(self.slug)
            .join("project.json")
    }

    pub(super) fn render_twice(self, root: &Path, stage: &Path) -> Result<Catalog> {
        let source = self.source();
        let bytes = store::read_bounded(&location(root, &source)?, MAX_PROJECT_BYTES)?;
        verify_source(&bytes)?;
        let bake = |pass: &str| {
            let dir = stage.join(pass);
            store::write_atomic_bytes(&dir.join(&source), MAX_PROJECT_BYTES, &bytes)?;
            self.bake(&dir, &source)
        };
        let first = bake("first")?;
        let second = bake("second")?;
        first.verify_repeat(&second)?;
        Ok(first)
    }

    fn bake(self, root: &Path, source: &Path) -> Result<Catalog> {
        let [sampled, synth] = self
            .preset_ids()
            .map(|id| root.join("presets/kits").join(id).with_extension("json"));
        let summary = render_kit(&KitRenderOptions {
            source_project: &root.join(source),
            out_samples: Some(&root.join(self.samples())),
            out_preset: Some(&sampled),
            out_synth_preset: Some(&synth),
            out_voices_dir: Some(&root.join("presets/drums")),
            kit_name_override: Some(self.name),
            sample_rate: SAMPLE_RATE,
            extra_sample_dirs: &[],
            sample_roots_only: true,
        })?;
        let assemble = |path: &Path| -> Result<RackPatch> {
            let mut preset = load_preset(path)?;
            preset
                .patch
                .set_gain_db(preset.patch.gain_db() + self.trim_db)?;
            save_preset(path, &preset)?;
            Ok(load_preset(path)?.patch)
        };
        let sampled_patch = assemble(&sampled)?;
        let synth_patch = assemble(&synth)?;
        verify_kit(root, &summary, &sampled_patch, &synth_patch)?;
        let mut catalog = Catalog::default();
        catalog.collect(root, &sampled)?;
        catalog.collect(root, &synth)?;
        for v in &summary.voices {
            catalog.collect(root, &v.wav_path)?;
        }
        for v in &summary.voice_presets {
            catalog.collect(root, &v.path)?;
        }
        Ok(catalog)
    }
}

/// A sampler can print an entire performance. The corresponding synth pad
/// must be able to reproduce it from one trigger and its own zone alone.
fn verify_source(bytes: &[u8]) -> Result<()> {
    let (project, flags) = parse_document_json(bytes)?;
    ensure!(
        flags.is_empty()
            && project.ducks.is_empty()
            && project.modulations.is_empty()
            && project.macros.is_empty(),
        "Factory sources need dry voices without performance overrides, ducks, macros or song modulation"
    );
    ensure!(
        project.master.chain.is_empty()
            && project.master.modulators.is_empty()
            && project.master.out().pan() == 0.0,
        "Master processing or panning cannot be folded into a drum voice"
    );
    for rack in &project.racks {
        let patch = rack.voice_patch().with_context(|| {
            format!(
                "{}: factory sources must route voices directly to Master",
                rack.name
            )
        })?;
        ensure!(
            rack.out().output() == RackRef::Master
                && rack.out().sends().is_empty()
                && rack.modulators.is_empty(),
            "{}: routing and rack modulators cannot be embedded in a synth pad",
            rack.name
        );
        ensure!(
            !patch.has_samplers(),
            "{}: factory sources must synthesize every voice without external media",
            rack.name
        );
    }
    let score = project.compile()?;
    for rack in &project.racks {
        let idx = score.rack_index(rack.id).context("Missing source rack")?;
        let mut hits = score
            .events
            .iter()
            .filter(|e| usize::from(e.rack_idx) == idx);
        ensure!(
            hits.next()
                .is_some_and(|e| e.chord_tones().is_empty() && e.lock_len == 0)
                && hits.next().is_none(),
            "{}: provide one trigger without chord tones or control locks",
            rack.name
        );
    }
    Ok(())
}

fn verify_kit(
    root: &Path,
    summary: &KitRenderSummary,
    sampled: &RackPatch,
    synth: &RackPatch,
) -> Result<()> {
    let n = summary.voices.len();
    ensure!(
        n > 0
            && sampled.zones().len() == n
            && synth.zones().len() == n
            && summary.voice_presets.len() == n,
        "Mismatched kit and single-voice outputs"
    );
    ensure!(
        !synth.panel_pins().is_empty() && !synth.has_samplers(),
        "Synth kit needs playable pinned controls and self-contained voices"
    );
    let mut notes = std::collections::BTreeSet::new();
    for (i, voice) in summary.voices.iter().enumerate() {
        let midi = voice.midi;
        ensure!(
            notes.insert(midi),
            "{}: duplicate MIDI assignment {midi}",
            voice.name
        );
        for pad in [&sampled.zones()[i], &synth.zones()[i]] {
            ensure!(
                pad.name() == voice.name
                    && (pad.low_midi(), pad.high_midi(), pad.root_midi()) == (midi, midi, midi)
                    && pad.choke_group() == voice.choke_group,
                "{}: mismatched pad assignment",
                voice.name
            );
        }
        let single = load_preset(&summary.voice_presets[i].path)?;
        ensure!(
            single.patch.tune_semitones() == synth.tune_semitones()
                && single.patch.cutoff_hz() == synth.cutoff_hz()
                && single.patch.resonance() == synth.resonance(),
            "{}: move voice-specific tuning and filtering into the zone before assembling a kit",
            voice.name
        );
        ensure!(
            single.patch.zones().len() == 1
                && single.patch.first_zone().root_midi() == midi
                && !single.patch.panel_pins().is_empty(),
            "{}: invalid single-voice preset or missing pins",
            voice.name
        );
        let path = sampled
            .sampler_modules()
            .find(|(id, _, _, _)| *id == sampled.zones()[i].id())
            .and_then(|(_, _, _, module)| module.path.as_deref())
            .context("Missing sampler path")?;
        ensure!(
            location(root, Path::new(path))? == voice.wav_path,
            "{}: wrong sample path {path}",
            voice.name
        );
        let sample = load_sample_file(&voice.wav_path, None)?;
        let meta = &sample.meta;
        ensure!(
            sample.frames == voice.frames
                && sample.sample_rate == SAMPLE_RATE
                && u16::from(sample.channels) == voice.channels
                && meta.has_root
                && meta.root_midi == midi
                && meta.low_midi == Some(midi)
                && meta.high_midi == Some(midi)
                && meta.low_vel == Some(0)
                && meta.high_vel == Some(127),
            "{}: wrong WAV format or RIFF mappings",
            voice.name
        );
    }
    for patch in [sampled, synth] {
        play_pads(root, patch).with_context(|| format!("Auditioning {}", patch.kit_name()))?;
    }
    Ok(())
}

fn play_pads(root: &Path, patch: &RackPatch) -> Result<()> {
    let mut project = Project::empty();
    let count = patch.zones().len() as u32;
    let events = patch
        .zones()
        .iter()
        .enumerate()
        .map(|(i, pad)| NoteEvent::midi(i as u32, pad.root_midi()).with_velocity(Velocity::MAX))
        .collect();
    project.nodes.push(Node::named(
        1,
        "Triggers",
        NodeBody::Notes {
            length_steps: count,
            events,
        },
    ));
    project.racks.push(Rack::voice(1, "Kit", patch.clone()));
    let mut lane = Lane::new(1, "Pads", 1);
    lane.placements.push(Placement::new(1, 1, 0, count));
    project.lanes.push(lane);
    let score = project.compile()?;
    let mut library = SampleLibrary::from_roots_only(&[], Some(&root.join("audition.json")));
    let samples = load_project_samples(&score, &mut library);
    ensure_samples_ready(&samples.issues)?;
    for (step, pad) in patch.zones().iter().enumerate() {
        let (_, pcm) = render_schedule_pcm(
            &[(0, &score)],
            step as u64,
            1,
            samples.bank.clone(),
            SAMPLE_RATE,
        )?;
        ensure!(
            pcm.iter().any(|s| *s != [0, 0]),
            "{} did not sound on MIDI {}",
            pad.name(),
            pad.root_midi()
        );
    }
    Ok(())
}
