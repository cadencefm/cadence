//! A file read no further than its cap, and a file replaced wholly or not at all.

use cadence_model::store::StoreError;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// How many names are tried for the file a replacement is first written to.
const PARTIAL_NAMES: u32 = 16;

fn failed<W>(error: &io::Error) -> StoreError<W> {
    match error.kind() {
        io::ErrorKind::NotFound => StoreError::Missing,
        kind => StoreError::Io(kind),
    }
}

/// Everything kept at `path`, which is no more than `cap` bytes.
pub(crate) fn read<W>(path: &Path, cap: u64) -> Result<Vec<u8>, StoreError<W>> {
    let file = File::open(path).map_err(|error| failed(&error))?;
    let stated = file.metadata().map_err(|error| failed(&error))?.len();
    if stated > cap {
        return Err(StoreError::TooLarge);
    }
    // A file can grow after it says how long it is, so the read is capped too.
    let mut bytes = Vec::with_capacity(usize::try_from(stated).unwrap_or(0));
    let within = file.take(cap.saturating_add(1));
    let read = { within }.read_to_end(&mut bytes);
    read.map_err(|error| StoreError::Io(error.kind()))?;
    if bytes.len() as u64 > cap {
        return Err(StoreError::TooLarge);
    }
    Ok(bytes)
}

/// Puts `bytes` at `path` in the place of anything kept there, wholly or not at all.
///
/// They are written to a file of their own beside it, which takes its name only once
/// all of them are on the disk. A link at `path` is followed, so what it points to is
/// what is replaced.
pub(crate) fn replace<W>(path: &Path, bytes: &[u8]) -> Result<(), StoreError<W>> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let (mut file, partial) = partial_beside(&target)?;
    let written = write(&mut file, bytes, &target).and_then(|()| fs::rename(&partial, &target));
    drop(file);
    if let Err(error) = written {
        // Nothing has its name yet; what was at `path` is as it was.
        let _ = fs::remove_file(&partial);
        return Err(StoreError::Io(error.kind()));
    }
    // The name is on the disk once its directory is. A directory that cannot be
    // opened for that leaves the file replaced all the same.
    if let Some(Ok(directory)) = target.parent().map(File::open) {
        let _ = directory.sync_all();
    }
    Ok(())
}

fn write(file: &mut File, bytes: &[u8], target: &Path) -> io::Result<()> {
    file.write_all(bytes)?;
    if let Ok(replaced) = fs::metadata(target) {
        file.set_permissions(replaced.permissions())?;
    }
    file.sync_all()
}

/// A new, empty file beside `target`, and its path.
fn partial_beside<W>(target: &Path) -> Result<(File, PathBuf), StoreError<W>> {
    let name = target
        .file_name()
        .ok_or(StoreError::Io(io::ErrorKind::InvalidInput))?;
    let mut taken = io::ErrorKind::AlreadyExists;
    for attempt in 0..PARTIAL_NAMES {
        let mut partial = std::ffi::OsString::from(".");
        partial.push(name);
        partial.push(format!(".{}-{attempt}.partial", std::process::id()));
        let partial = target.with_file_name(partial);
        let made = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&partial);
        match made {
            Ok(file) => return Ok((file, partial)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                taken = error.kind();
                break;
            }
        }
    }
    Err(StoreError::Io(taken))
}
