//! Voice racks, instrument templates and preset-backed choices.
use super::{
    KitSourceChoice, Project, RackTemplate, RefChoice, Rows, SamplerSourceChoice, WorkflowDraft,
};
use crate::drafts::workflow_view::rack_display_name;

impl<T> Rows<'_, T> {
    fn preset(&mut self, preset: &super::super::PresetChoiceItem, value: fn(String) -> T) {
        let category = preset.category.as_deref().unwrap_or("Rack");
        self.item(
            None,
            preset.name.clone(),
            format!("{} · {category} preset", preset.id),
            value(preset.id.clone()),
        );
    }
}

impl WorkflowDraft {
    pub(super) fn templates(&self, _project: &Project, out: &mut Rows<'_, RackTemplate>) {
        for (key, label, tmpl, detail) in [
            (
                's',
                "Synth",
                RackTemplate::Synth,
                "Init Synth Rack (VCO → Filter → VCA → Out) or Rack presets",
            ),
            (
                'm',
                "Sampler",
                RackTemplate::Sampler,
                "Blank Sampler Rack, Sample Browser, or Rack presets",
            ),
            (
                'd',
                "Kit / Multi-Zone",
                RackTemplate::Kit,
                "Blank sample or synth multi-zone Kit Rack, folder import, or Kit presets",
            ),
            (
                'u',
                "Modular",
                RackTemplate::Modular,
                "Blank Eurorack Modular canvas (Out module ready to patch)",
            ),
        ] {
            out.shortcut(key, label, detail, tmpl);
        }
    }

    pub(super) fn presets(&self, _project: &Project, out: &mut Rows<'_, Option<String>>) {
        if let Some(sound) = self.sound() {
            let default_label = sound.rack_template.default_preset_name();
            out.item(
                None,
                default_label.into(),
                format!(
                    "init · neutral {} Rack template",
                    sound.rack_template.label()
                ),
                None,
            );
            for preset in &sound.rack_presets {
                out.preset(preset, Some);
            }
        }
    }

    pub(super) fn samples(&self, _project: &Project, out: &mut Rows<'_, SamplerSourceChoice>) {
        if let Some(sound) = self.sound() {
            if let Some((path, label)) = &sound.sample {
                out.item(
                    None,
                    label.clone(),
                    format!("Selected sample · {path}"),
                    SamplerSourceChoice::SelectedSample,
                );
            }
            out.shortcut(
                's',
                "Blank Sampler",
                "Empty neutral Sampler Rack · assign a sample later in Sample Browser",
                SamplerSourceChoice::Blank,
            );
            out.shortcut(
                'b',
                if sound.sample.is_some() {
                    "Browse / replace sample file…"
                } else {
                    "Browse sample files…"
                },
                "Open Sample Browser to audition & choose an audio file",
                SamplerSourceChoice::Browse,
            );
            for preset in &sound.rack_presets {
                out.preset(preset, SamplerSourceChoice::Preset);
            }
        }
    }

    pub(super) fn kits(&self, _project: &Project, out: &mut Rows<'_, KitSourceChoice>) {
        if let Some(sound) = self.sound() {
            out.shortcut(
                'b',
                "Blank Kit",
                "Empty multi-zone kit · add a sample to create a zone",
                KitSourceChoice::Blank,
            );
            out.shortcut(
                's',
                "Blank Synth Kit",
                "Pure-synthesis starter drum zones (BD, SD, CH, OH with hat choke group)",
                KitSourceChoice::BlankSynth,
            );
            out.shortcut(
                'f',
                "Sample folder…",
                "Import a folder of audio files with RIFF inst/smpl & key splits",
                KitSourceChoice::Folder,
            );
            for kit in sound.rack_presets.iter().filter(|p| p.is_kit) {
                out.preset(kit, KitSourceChoice::Preset);
            }
        }
    }

    pub(super) fn preset_categories(&self, _project: &Project, out: &mut Rows<'_, &'static str>) {
        for (key, cat, detail) in [
            ('s', "Synth", "Subtractive / FM / polyphonic synth patch"),
            ('m', "Sampler", "Single-zone sample instrument"),
            ('d', "Drums", "Single-voice drum or percussion synth"),
            ('t', "Kit", "Multi-zone drum kit or key-mapped instrument"),
            ('u', "Modular", "Complex custom Eurorack patch"),
        ] {
            out.shortcut(key, cat, detail, cat);
        }
    }

    pub(super) fn voice_racks(&self, project: &Project, out: &mut Rows<'_, RefChoice>) {
        for r in project.voice_racks() {
            let zones = r.voice_patch().map_or(0, |p| p.zones().len());
            out.existing(
                r.id,
                r.name.clone(),
                format!(
                    "Rack ({zones}z) → {} · #{}",
                    rack_display_name(project, r.out().output()),
                    r.id
                ),
            );
        }
        out.create(
            "New Sound Rack",
            "Stage a Sound Rack (Synth, Sampler, Kit, or Modular) with its own Out strip",
        );
    }
}
