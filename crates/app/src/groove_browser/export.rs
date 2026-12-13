//! A named groove is exported from the durable Filter binding. Publication
//! cannot edit the graph or install the resulting bank in the running mixer.
use super::summarize_groove_brief;
use crate::confirmation::ApprovedGrooveExport;
use crate::generation::Generation;
use crate::value_editor::ValueInput;
use crate::{AssetCatalogs, DurableDocument, HostIo, Id, PersistenceStamp};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::filter_patterns::{
    format_groove_name_with_id, next_available_id, strip_groove_id_prefix, upsert_groove,
    CompiledFilterPattern, FilterEnvPreset, DEFAULT_GROOVE_BANK_FILE, FILTER_ENV_PATTERN_COUNT,
};
use cadence_core::mixer::EffectKind;
use cadence_core::store::WriteMode;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, PartialEq)]
struct Destination {
    base: PathBuf,
    relative: PathBuf,
}

impl Destination {
    fn path(&self) -> PathBuf {
        self.base.join(&self.relative)
    }
}

/// One value-entry session freezes the source, destination and slot list.
/// Keystrokes can preview the operation without reading the filesystem.
#[derive(Debug, PartialEq)]
pub(crate) struct GrooveSave {
    stamp: PersistenceStamp,
    bank: Generation,
    compiled: CompiledFilterPattern,
    destination: Destination,
    existing: Option<Vec<FilterEnvPreset>>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct GrooveExport {
    source: Arc<GrooveSave>,
    preset: FilterEnvPreset,
}

impl GrooveSave {
    pub(crate) fn destination(&self) -> PathBuf {
        self.destination.path()
    }

    pub(crate) fn relative_destination(&self) -> &Path {
        &self.destination.relative
    }

    fn slots(&self) -> &[FilterEnvPreset] {
        self.existing.as_deref().unwrap_or_default()
    }

    pub(crate) fn hint(&self) -> String {
        let last = FILTER_ENV_PATTERN_COUNT - 1;
        match next_available_id(self.slots()) {
            Some(id) => format!("Name (auto slot {id:02}) or 'NN Name' to target slot 00–{last}"),
            None => format!("Bank full · enter 'NN Name' to replace a slot from 00–{last}"),
        }
    }

    pub(crate) fn plan(self: &Arc<Self>, name: &str) -> Result<GrooveExport> {
        let name = name.trim();
        ensure!(!name.is_empty(), "Enter a groove name");
        ensure!(
            !name.chars().any(char::is_control),
            "Groove name cannot contain control characters"
        );
        let explicit = name
            .split_once(char::is_whitespace)
            .filter(|(head, _)| head.bytes().all(|c| c.is_ascii_digit()));
        let (id, label) = if let Some((head, label)) = explicit {
            let slot = head
                .parse::<u8>()
                .ok()
                .filter(|id| usize::from(*id) < FILTER_ENV_PATTERN_COUNT)
                .with_context(|| {
                    format!("Groove slot must be 00–{}", FILTER_ENV_PATTERN_COUNT - 1)
                })?;
            (slot, label.trim_start())
        } else if let Some(existing) = self.slots().iter().find(|g| {
            g.category.eq_ignore_ascii_case("Custom")
                && strip_groove_id_prefix(&g.name).eq_ignore_ascii_case(name)
        }) {
            (existing.id, name)
        } else {
            (
                next_available_id(self.slots())
                    .context("Bank full · prefix a slot number to replace a groove")?,
                name,
            )
        };
        let preset = FilterEnvPreset::from_compiled(
            id,
            format_groove_name_with_id(id, label),
            "Custom",
            self.compiled,
        )?;
        Ok(GrooveExport {
            source: Arc::clone(self),
            preset,
        })
    }
}

impl GrooveExport {
    fn previous(&self) -> Option<&FilterEnvPreset> {
        self.source.slots().iter().find(|g| g.id == self.preset.id)
    }

    pub(crate) fn preview(&self) -> String {
        let verb = if self.previous().is_some() {
            "Update"
        } else {
            "Save"
        };
        format!(
            "{verb} slot {:02} → '{}' (1/{} · {}st)",
            self.preset.id, self.preset.name, self.preset.resolution, self.preset.length
        )
    }

    pub(crate) fn prompt(&self) -> String {
        let destination = self.source.relative_destination().display();
        let slot = self.preset.id;
        let name = &self.preset.name;
        match self.previous() {
            Some(prior) => format!(
                "{destination}\nReplace slot {slot:02} · no undo · '{}'\nWith '{name}'",
                prior.name
            ),
            None => format!("{destination}\nAdd slot {slot:02} · no undo\n'{name}'"),
        }
    }
}

pub(super) struct GroovePrompt {
    pub(super) save: Arc<GrooveSave>,
    pub(super) current: String,
    pub(super) initial: String,
}

pub(super) enum GrooveRequest {
    Submit(Arc<GrooveExport>),
    Replace(ApprovedGrooveExport),
}

pub(super) enum GrooveResult {
    Confirm(Arc<GrooveExport>),
    Published(String),
}

pub(super) struct GrooveContext<'a> {
    pub(super) document: DurableDocument<'a>,
    pub(super) project_file: Option<&'a Path>,
    pub(super) assets: &'a AssetCatalogs,
    pub(super) io: &'a dyn HostIo,
}

impl GrooveContext<'_> {
    pub(super) fn prepare(&self, device_id: Id) -> Result<GroovePrompt> {
        let project = self.document.project();
        let (_, dev) = project.device(device_id).context("Filter effect missing")?;
        let EffectKind::Filter(fp) = dev.kind else {
            bail!("{} is not a Filter effect", dev.name);
        };
        let (compiled, default_name, source) = match fp.env_node_id {
            Some(nid) => {
                let compiled = project
                    .compile_filter_node(nid)
                    .context("Active Filter node cannot be exported as a groove")?;
                let name = project
                    .node(nid)
                    .context("Filter node missing")?
                    .display_name();
                (compiled, name.clone(), format!("Node: {name}"))
            }
            None => {
                let preset = self
                    .assets
                    .filter_grooves()
                    .get(fp.env_pattern)
                    .with_context(|| {
                        format!(
                            "Groove slot {:02} is missing from the active bank",
                            fp.env_pattern
                        )
                    })?;
                let stem = strip_groove_id_prefix(&preset.name);
                (
                    preset.compile(),
                    format!("{stem} Custom"),
                    preset.name.clone(),
                )
            }
        };
        let summary =
            summarize_groove_brief(compiled.resolution, compiled.length, compiled.smooth_attack);
        let destination = self.destination()?;
        let path = destination.path();
        let existing = if self.io.exists(&path) {
            Some(self.io.load_filter_grooves_file(&path)?.grooves().to_vec())
        } else {
            None
        };
        let save = GrooveSave {
            stamp: self.document.stamp(),
            bank: self.assets.groove_generation(),
            compiled,
            destination,
            existing,
        };
        Ok(GroovePrompt {
            save: Arc::new(save),
            current: format!("{source} · {summary}"),
            initial: default_name,
        })
    }

    /// New exports are discoverable without shadowing the default bank at startup.
    /// An existing default is editable only when this project owns and uses it.
    fn destination(&self) -> Result<Destination> {
        let io = self.io;
        let base = io.canonicalize(self.document.asset_base())?;
        let presets = Path::new("presets");
        let dir = base.join(presets);
        if io.exists(&dir) {
            ensure!(
                io.is_dir(&dir) && io.canonicalize(&dir)? == dir,
                "Use a project presets directory without redirection"
            );
        }
        if let Some(factory) = io.bundled_presets_dir() {
            let factory = if io.exists(&factory) {
                io.canonicalize(&factory)?
            } else {
                factory
            };
            ensure!(
                !dir.starts_with(&factory),
                "Bundled presets are read-only. Save the project elsewhere first."
            );
        }
        let standard = dir.join(DEFAULT_GROOVE_BANK_FILE);
        let local = self.project_file.is_some()
            && io.is_file(&standard)
            && self
                .assets
                .filter_grooves()
                .source_path()
                .is_some_and(|path| {
                    io.canonicalize(path)
                        .is_ok_and(|resolved| resolved == standard)
                });
        let file = if local {
            DEFAULT_GROOVE_BANK_FILE
        } else {
            "custom.grooves.json"
        };
        let destination = Destination {
            base,
            relative: presets.join(file),
        };
        let path = destination.path();
        if io.exists(&path) {
            ensure!(
                io.is_file(&path) && io.canonicalize(&path)? == path,
                "Choose a regular project groove bank at {}",
                path.display()
            );
        }
        Ok(destination)
    }

    pub(super) fn submit(
        &self,
        input: &ValueInput,
        request: GrooveRequest,
    ) -> Result<GrooveResult> {
        let plan = match &request {
            GrooveRequest::Submit(plan) => plan.as_ref(),
            GrooveRequest::Replace(approved) => approved.plan(),
        };
        let source = &plan.source;
        ensure!(
            input.owns_groove_save(source)
                && self.document.stamp() == source.stamp
                && self.assets.groove_generation() == source.bank
                && self.destination()? == source.destination,
            "Groove source or destination changed. Reopen Save Filter Groove."
        );
        let path = source.destination();
        let (mode, mut grooves) = match (&source.existing, &request) {
            (Some(_), GrooveRequest::Submit(plan)) => {
                return Ok(GrooveResult::Confirm(Arc::clone(plan)))
            }
            (Some(expected), GrooveRequest::Replace(_)) => {
                let current = self.io.load_filter_grooves_file(&path)?;
                ensure!(
                    current.grooves() == expected,
                    "Groove bank changed. Review the destination again."
                );
                (WriteMode::Replace, expected.clone())
            }
            (None, GrooveRequest::Submit(_)) => (WriteMode::CreateNew, Vec::new()),
            (None, GrooveRequest::Replace(_)) => {
                bail!("Groove bank replacement requires an existing bank")
            }
        };
        upsert_groove(&mut grooves, plan.preset.clone())?;
        self.io.save_filter_grooves_file(&path, &grooves, mode)?;
        Ok(GrooveResult::Published(format!(
            "Saved '{}' → {} · active Filter unchanged",
            plan.preset.name,
            path.display()
        )))
    }
}
