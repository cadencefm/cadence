//! Resolve a project and its matching catalogs before changing the running session.
use super::playback::assets;
use crate::*;

use cadence_core::config::UserConfig;
use cadence_core::presets::PresetCatalog;

pub(super) struct IncomingSong {
    pub(super) project: Project,
    pub(super) flags: LiveFlags,
    pub(super) destination: DocumentPath,
    pub(super) catalogs: assets::ProjectCatalogs,
    pub(super) status: Option<String>,
    pub(super) original: Option<PathBuf>,
}

impl SessionSource {
    pub(super) fn prepare(
        self,
        io: &dyn HostIo,
        config: &UserConfig,
        search: assets::PresetSearch<'_>,
    ) -> Result<IncomingSong> {
        let source = self.resolve(io);
        let destination = source.destination();
        let base = absolute_parent_with_io(io, destination.path())?;
        let presets = search.discover_presets(io, destination.path(), &base, config);
        let (project, flags, status) = source.read(io, config, presets.catalog())?;
        let catalogs =
            assets::ProjectCatalogs::from_presets(io, &base, presets, project.groove_bank.as_ref());
        let original = match source {
            Self::Open(path) | Self::Import(path) => Some(path),
            Self::Empty | Self::Demo => None,
        };
        Ok(IncomingSong {
            project,
            flags,
            destination,
            catalogs,
            status,
            original,
        })
    }

    fn resolve(self, io: &dyn HostIo) -> Self {
        match self {
            Self::Open(path) if io.is_external_song(&path) => Self::Import(path),
            other => other,
        }
    }

    fn destination(&self) -> DocumentPath {
        match self {
            Self::Open(path) => DocumentPath::Opened(path.clone()),
            Self::Import(path) => DocumentPath::Suggested(path.with_extension("cadence.json")),
            Self::Empty | Self::Demo => DocumentPath::Suggested("cadence-project.json".into()),
        }
    }

    fn read(
        &self,
        io: &dyn HostIo,
        config: &UserConfig,
        presets: &PresetCatalog,
    ) -> Result<(Project, LiveFlags, Option<String>)> {
        match self {
            Self::Open(path) => {
                let (project, flags) = io.load_document(path)?;
                Ok((project, flags, None))
            }
            Self::Import(path) => {
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                let Some(spec) = find_import_format_for_path(io, path) else {
                    // Let the format owner report a disabled codec before reading the file.
                    let _ = io.import_bytes_with_presets(ext, &[], "", presets)?;
                    anyhow::bail!("Unsupported import format for {}", path.display());
                };
                let bytes = io
                    .read_bounded(path, spec.max_bytes)
                    .with_context(|| format!("Failed to read external song {}", path.display()))?;
                let fallback = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(spec.label);
                let imported = io.import_bytes_with_presets(ext, &bytes, fallback, presets)?;
                Ok((
                    imported.project,
                    LiveFlags::default(),
                    Some(imported.status_line),
                ))
            }
            Self::Empty => Ok((
                Project::empty_with_config(config),
                LiveFlags::default(),
                None,
            )),
            Self::Demo => Ok((Project::demo(), LiveFlags::default(), None)),
        }
    }
}
