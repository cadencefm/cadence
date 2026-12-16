//! Address translation for projects, performance snapshots and take edits.
use crate::material::{Edit, Project};
use crate::rack::{
    module_sample_key, ModuleKind, ModuleSampleKey, RackModule, RackPatch, SamplerModule,
};
use crate::score::ScoreWindow;
use std::collections::HashMap;

/// Changes of sample address when a song moves. A single sampler slot
/// can contain different files in different edits. Resolve each source
/// locator once and translate it consistently across all those revisions.
#[derive(Default)]
pub struct SampleRelocation {
    paths: HashMap<String, Option<String>>,
}

impl SampleRelocation {
    pub fn include(
        &mut self,
        project: &Project,
        mut resolve: impl FnMut(ModuleSampleKey, &str) -> Option<String>,
    ) {
        for rack in project.voice_racks() {
            let Some(patch) = rack.voice_patch() else {
                continue;
            };
            for (zone, _, module, sample) in patch.sampler_modules() {
                let Some(path) = sample.path.as_deref() else {
                    continue;
                };
                self.remember(path, || {
                    resolve(module_sample_key(rack.id, zone, module), path)
                });
            }
        }
    }

    fn remember(&mut self, path: &str, resolve: impl FnOnce() -> Option<String>) {
        if !self.paths.contains_key(path) {
            self.paths
                .insert(path.to_owned(), resolve().filter(|new| new != path));
        }
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        for path in self.paths.values().flatten() {
            SamplerModule::validate_path(path)?;
        }
        Ok(())
    }

    pub fn changes_paths(&self) -> bool {
        self.paths.values().any(Option::is_some)
    }

    pub fn apply_to_project(&self, project: &mut Project) -> bool {
        let mut changed = false;
        for rack in project.voice_racks_mut() {
            if let Some(patch) = rack.voice_patch_mut() {
                changed |= self.apply_patch(patch);
            }
        }
        changed
    }

    /// The compiled module graph contains slots and routing only. The
    /// score keeps the filenames with the racks supplying those slots.
    pub fn apply_to_score(&self, score: &mut ScoreWindow) {
        for rack in &mut score.racks {
            if let Some(patch) = rack.voice_mut() {
                self.apply_patch(patch);
            }
        }
    }

    fn apply_patch(&self, patch: &mut RackPatch) -> bool {
        let mut changed = false;
        for (_, _, sample) in patch.sampler_modules_mut() {
            changed |= self.apply_sample(sample);
        }
        changed
    }

    fn apply_sample(&self, sample: &mut SamplerModule) -> bool {
        let Some(path) = &mut sample.path else {
            return false;
        };
        let Some(Some(next)) = self.paths.get(path) else {
            return false;
        };
        path.clone_from(next);
        true
    }

    /// Historical revisions may contain recordings absent from the current mix.
    pub fn for_project(
        &mut self,
        project: &mut Project,
        resolve: &impl Fn(&str) -> Option<String>,
    ) -> bool {
        self.include(project, |_, locator| resolve(locator));
        self.apply_to_project(project)
    }

    /// Sample changes recorded as deltas must follow the same files as snapshots.
    pub fn for_edits(
        &mut self,
        edits: &mut [Edit],
        resolve: &impl Fn(&str) -> Option<String>,
    ) -> bool {
        let mut changed = false;
        for edit in edits {
            match edit {
                Edit::CreateRack { rack } => {
                    if let Some(patch) = rack.voice_patch_mut() {
                        changed |= self.patch(patch, resolve);
                    }
                }
                Edit::UpdateRackVoice { voice, .. } | Edit::ReplaceRackVoice { voice, .. } => {
                    changed |= self.patch(voice, resolve);
                }
                Edit::AddRackZone { zone, .. } => {
                    for module in &mut zone.modules {
                        changed |= self.module(module, resolve);
                    }
                }
                Edit::AddRackModule { module, .. } => changed |= self.module(module, resolve),
                // A new edit must decide whether a take can carry sample
                // addresses inside it, even if the live song no longer does.
                Edit::InsertStage { .. }
                | Edit::PutNode { .. }
                | Edit::RemoveNode { .. }
                | Edit::RenameNode { .. }
                | Edit::SetNote { .. }
                | Edit::SetRhythm { .. }
                | Edit::SetValue { .. }
                | Edit::ResizeNode { .. }
                | Edit::ForkNode { .. }
                | Edit::FreezeNode { .. }
                | Edit::SetVariationStep { .. }
                | Edit::SetNodeBypass { .. }
                | Edit::UpdateRackMeta { .. }
                | Edit::RemoveRackZone { .. }
                | Edit::ReorderRackZone { .. }
                | Edit::RemoveRackModule { .. }
                | Edit::RenameRackModule { .. }
                | Edit::SetRackModuleBypass { .. }
                | Edit::SetRackZoneMuted { .. }
                | Edit::SetRackZoneSolo { .. }
                | Edit::ConnectCable { .. }
                | Edit::DisconnectCable { .. }
                | Edit::PinPanelControl { .. }
                | Edit::UnpinPanelControl { .. }
                | Edit::RemoveRack { .. }
                | Edit::PutLane { .. }
                | Edit::RemoveLane { .. }
                | Edit::ReorderLane { .. }
                | Edit::AddLaunchable { .. }
                | Edit::DropLaunchable { .. }
                | Edit::PutPlacement { .. }
                | Edit::RemovePlacement { .. }
                | Edit::SetException { .. }
                | Edit::PutSection { .. }
                | Edit::RemoveSection { .. }
                | Edit::PutInstance { .. }
                | Edit::RemoveInstance { .. }
                | Edit::SetSectionValue { .. }
                | Edit::SetInstanceValue { .. }
                | Edit::SetSectionNodeOverride { .. }
                | Edit::SetInstanceNodeOverride { .. }
                | Edit::AddEffect { .. }
                | Edit::RemoveEffect { .. }
                | Edit::MoveEffect { .. }
                | Edit::UpdateEffect { .. }
                | Edit::AddRackModulator { .. }
                | Edit::RemoveRackModulator { .. }
                | Edit::UpdateRackModulator { .. }
                | Edit::AddRackModLink { .. }
                | Edit::RemoveRackModLink { .. }
                | Edit::SetParam { .. }
                | Edit::PutModulation { .. }
                | Edit::RemoveModulation { .. }
                | Edit::PutDuck { .. }
                | Edit::RemoveDuck { .. }
                | Edit::SetTempo { .. }
                | Edit::SetTimeSignature { .. }
                | Edit::SetKey { .. }
                | Edit::SetHarmony { .. }
                | Edit::SetFeel { .. }
                | Edit::SetEndRule { .. }
                | Edit::SetBars { .. }
                | Edit::RenameProject { .. }
                | Edit::SetLiveTiming { .. }
                | Edit::SetMacroValue { .. }
                | Edit::PutMacro { .. }
                | Edit::RemoveMacro { .. } => {}
            }
        }
        changed
    }

    fn patch(&mut self, patch: &mut RackPatch, resolve: &impl Fn(&str) -> Option<String>) -> bool {
        let mut changed = false;
        for (_, _, sample) in patch.sampler_modules_mut() {
            changed |= self.resolve_sample(sample, resolve);
        }
        changed
    }

    fn module(
        &mut self,
        module: &mut RackModule,
        resolve: &impl Fn(&str) -> Option<String>,
    ) -> bool {
        let ModuleKind::Sampler(sample) = &mut module.kind else {
            return false;
        };
        self.resolve_sample(sample, resolve)
    }

    fn resolve_sample(
        &mut self,
        sample: &mut SamplerModule,
        resolve: &impl Fn(&str) -> Option<String>,
    ) -> bool {
        if let Some(path) = &sample.path {
            self.remember(path, || resolve(path));
        }
        self.apply_sample(sample)
    }
}
