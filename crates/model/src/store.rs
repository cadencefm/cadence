//! Where songs are kept, and why what was found there was not what was asked for.
//!
//! The interface sits beside the value it stores. Whoever keeps songs on a disk
//! implements it, a test implements it in memory, and a session is handed one without
//! learning which.

mod fault;

pub use fault::{Fault, Kind, Place, Step, Unparsed, Why};

use crate::groove_bank::GrooveBankRef;
use crate::project::Project;
use cadence_sound::filter_grooves::{BankFingerprint, GrooveBank};
use cadence_sound::sample::{ModuleSampleKey, SampleData, Undecoded};
use std::io;
use std::path::Path;
use std::sync::Arc;

/// Why something was not loaded or not saved. `W` is why what is kept there is not
/// what was asked for: a [`Fault`] in a file that is written out, and what its decoder
/// made of a file of audio.
#[derive(Clone, Debug, PartialEq)]
pub enum StoreError<W = Fault> {
    /// Nothing is kept there.
    Missing,
    /// What is kept there is not a file but a folder, a pipe, a socket or a device, so it
    /// was neither read nor written.
    NotAFile,
    /// The place could not be read or written.
    Io(io::ErrorKind),
    /// What is kept there is marked to be read and not written, so it was left as it
    /// was.
    ReadOnly,
    /// More is kept there than a file of its kind holds, so none of it was read; or
    /// what a save would keep there is more than a load of its kind reads, so nothing
    /// was written.
    TooLarge,
    /// What is kept there is not what was asked for.
    Malformed(W),
}

/// Something a song names that was not read as the song names it.
#[derive(Clone, Debug, PartialEq)]
pub enum Unread {
    /// Its groove bank. Every slot plays what an empty slot does.
    GrooveBank(StoreError),
    /// Its groove bank, read, holding other grooves than the bank the song names: it
    /// has changed since the song was kept. The slots play what it holds.
    GrooveBankChanged {
        named: BankFingerprint,
        found: BankFingerprint,
    },
    /// The file a sampler names. The sampler is silent.
    Sample {
        sampler: ModuleSampleKey,
        why: StoreError<Undecoded>,
    },
}

/// A song as it is kept: its project, and what was found of what the project names.
#[derive(Clone, Debug)]
pub struct Kept {
    pub project: Project,
    /// The groove bank the song names. An empty one when it names none, or names one
    /// that was not read.
    pub grooves: GrooveBank,
    /// The sample of each sampler whose file was read.
    pub samples: Vec<(ModuleSampleKey, Arc<SampleData>)>,
    pub unread: Vec<Unread>,
}

/// The sample in a file a sampler names, or why it was not read.
type Read = Result<Arc<SampleData>, StoreError<Undecoded>>;

/// Somewhere songs are kept, each at a path, with the groove banks and samples they
/// name.
pub trait SongStore {
    /// The project kept at `path`, without what it names.
    fn load(&self, path: &Path) -> Result<Project, StoreError>;

    /// Keeps `project` at `path` in the place of anything already there, wholly or not
    /// at all. A project whose file would be more than a load reads is refused with
    /// [`StoreError::TooLarge`], and what was there is left as it was.
    fn save(&self, path: &Path, project: &Project) -> Result<(), StoreError>;

    /// The groove bank a song names. `song` is where the song is kept, once it has
    /// been: what a song names is looked for from there first.
    fn groove_bank(
        &self,
        song: Option<&Path>,
        named: &GrooveBankRef,
    ) -> Result<GrooveBank, StoreError>;

    /// The sample in the file a sampler of a song names.
    fn sample(
        &self,
        song: Option<&Path>,
        named: &str,
    ) -> Result<Arc<SampleData>, StoreError<Undecoded>>;

    /// The song kept at `path` with what it names. A project that is read is a song
    /// that opens: what it names and is not read is said, and left out.
    fn open(&self, path: &Path) -> Result<Kept, StoreError> {
        let project = self.load(path)?;
        let mut unread = Vec::new();
        let named = project.song().groove_bank.as_ref();
        let grooves = named.map(|named| self.groove_bank(Some(path), named));
        let grooves = match (named, grooves) {
            (Some(named), Some(Ok(grooves))) if grooves.fingerprint() != named.fingerprint() => {
                unread.push(Unread::GrooveBankChanged {
                    named: named.fingerprint(),
                    found: grooves.fingerprint(),
                });
                grooves
            }
            (_, Some(Ok(grooves))) => grooves,
            (_, Some(Err(why))) => {
                unread.push(Unread::GrooveBank(why));
                GrooveBank::empty()
            }
            (_, None) => GrooveBank::empty(),
        };
        // A file several samplers name is read once.
        let mut files: Vec<(&str, Read)> = Vec::new();
        let mut samples = Vec::new();
        for (sampler, named) in project.mixer().sampled() {
            let read = match files.iter().find(|(file, _)| *file == named) {
                Some((_, read)) => read.clone(),
                None => {
                    let read = self.sample(Some(path), named);
                    files.push((named, read.clone()));
                    read
                }
            };
            match read {
                Ok(sample) => samples.push((sampler, sample)),
                Err(why) => unread.push(Unread::Sample { sampler, why }),
            }
        }
        Ok(Kept {
            project,
            grooves,
            samples,
            unread,
        })
    }
}

#[cfg(test)]
mod tests;
