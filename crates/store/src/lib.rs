//! The filesystem: the one place below the program itself where a file is opened.
//!
//! A read stops at the cap of what it reads, and reads only a file. A write replaces a
//! file wholly or not at all, and never writes more than the read of its kind of file
//! takes; that length is all it asks of what it writes. Whatever is kept is read and
//! written through `cadence-formats` and `cadence-audio-codec`; this crate knows where
//! things are and those know what they are.
//!
//! Each storage interface is defined beside the value it stores and implemented here,
//! so a session is handed a store without learning that it is a disk.

mod file;

use cadence_audio_codec::{Unwritten, MAX_SAMPLE_FILE_BYTES};
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_formats::{groove_bank, project};
use cadence_model::groove_bank::GrooveBankRef;
use cadence_model::project::Project;
use cadence_model::store::{SongStore, StoreError};
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::sample::{SampleData, SampleMetadata, Undecoded};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The most a picture kept by [`Disk::save_png`] may be: 64 MiB, more than a screen
/// of 5120 by 2880 pixels takes at four bytes a pixel with no compression at all.
pub const MAX_PNG_BYTES: u64 = 64 << 20;

/// What every PNG begins with.
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

/// Why bytes handed over to be kept as a PNG were not: they do not begin as a PNG
/// does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotPng;

/// Songs, and the groove banks and samples they name, kept as files.
#[derive(Clone, Debug, Default)]
pub struct Disk {
    /// The folder the editor's own presets, kits and examples are in.
    data: Option<PathBuf>,
}

impl Disk {
    /// Files on the disk. `data` is the folder the editor's own presets, kits and
    /// examples are in, when it has one: what a song names and does not have beside
    /// itself is looked for there.
    pub fn new(data: Option<PathBuf>) -> Self {
        Self { data }
    }

    /// Everything in the file a song names. A name that says where the file is from the
    /// root is that file. Any other is the one beside the song if there is one, and
    /// otherwise the editor's own.
    fn named<W>(
        &self,
        song: Option<&Path>,
        named: &str,
        cap: u64,
    ) -> Result<Vec<u8>, StoreError<W>> {
        if Path::new(named).is_absolute() {
            return file::read(Path::new(named), cap);
        }
        let beside = song.and_then(Path::parent);
        let folders = [beside, self.data.as_deref()];
        for folder in folders.into_iter().flatten() {
            match file::read(&folder.join(named), cap) {
                Err(StoreError::Missing) => {}
                read => return read,
            }
        }
        Err(StoreError::Missing)
    }

    /// Keeps audio at `path` as a WAV, in the place of anything already there, wholly
    /// or not at all.
    pub fn save_wav(&self, path: &Path, audio: &SampleFrames) -> Result<(), StoreError<Unwritten>> {
        let wav = cadence_audio_codec::encode(audio, &SampleMetadata::default());
        let wav = wav.map_err(StoreError::Malformed)?;
        file::replace(path, &wav, MAX_SAMPLE_FILE_BYTES)
    }

    /// Keeps a picture the program made as a PNG at `path`, in the place of anything
    /// already there, wholly or not at all. Bytes that do not begin as a PNG does are
    /// not written.
    pub fn save_png(&self, path: &Path, png: &[u8]) -> Result<(), StoreError<NotPng>> {
        if !png.starts_with(&PNG_SIGNATURE) {
            return Err(StoreError::Malformed(NotPng));
        }
        file::replace(path, png, MAX_PNG_BYTES)
    }
}

impl SongStore for Disk {
    fn load(&self, path: &Path) -> Result<Project, StoreError> {
        let bytes = file::read(path, project::MAX_BYTES)?;
        project::decode(&bytes).map_err(StoreError::Malformed)
    }

    fn save(&self, path: &Path, project: &Project) -> Result<(), StoreError> {
        file::replace(path, &project::encode(project), project::MAX_BYTES)
    }

    fn groove_bank(
        &self,
        song: Option<&Path>,
        named: &GrooveBankRef,
    ) -> Result<GrooveBank, StoreError> {
        let bytes = self.named(song, named.path(), groove_bank::MAX_BYTES)?;
        groove_bank::decode(&bytes).map_err(StoreError::Malformed)
    }

    fn sample(
        &self,
        song: Option<&Path>,
        named: &str,
    ) -> Result<Arc<SampleData>, StoreError<Undecoded>> {
        let bytes = self.named(song, named, MAX_SAMPLE_FILE_BYTES)?;
        let extension = Path::new(named).extension().and_then(|kind| kind.to_str());
        let sample = cadence_audio_codec::decode(bytes, extension);
        sample.map(Arc::new).map_err(StoreError::Malformed)
    }
}

#[cfg(test)]
mod tests;
