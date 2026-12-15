//! A file read no further than its cap, and a file replaced wholly or not at all.

use cadence_model::store::StoreError;
use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// How many links are followed from a name before it is taken to lead round in a
/// circle.
const MOST_LINKS: usize = 32;

/// How many times a write tries to take its target's partial file while others are
/// taking it too.
const CLAIMS: usize = 8;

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
/// They are written to a partial file beside it, which takes its name only once all of
/// them are on the disk.
///
/// - A link at `path` is followed wherever it leads, whether or not anything is kept
///   there yet: what it names is written, and the link stays a link.
/// - A file marked read-only is not written.
/// - The partial file is never readable by more than the file it becomes: in the place
///   of a file it is private until it has that file's mode, and as a new file it has the
///   mode a new file has.
/// - A target has one partial file, named after it, which a write holds locked until it
///   has taken the target's name. One that nothing holds was left by a write that
///   stopped part way, and the next write of the same target clears it. While one write
///   holds it, another of the same target is refused. On a volume that keeps no locks
///   a partial file is taken to be held by nothing.
pub(crate) fn replace<W>(path: &Path, bytes: &[u8]) -> Result<(), StoreError<W>> {
    let target = led_to(path).map_err(|error| StoreError::Io(error.kind()))?;
    let kept = match fs::metadata(&target) {
        Ok(kept) => Some(kept),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(StoreError::Io(error.kind())),
    };
    if kept
        .as_ref()
        .is_some_and(|kept| kept.permissions().readonly())
    {
        return Err(StoreError::ReadOnly);
    }
    let partial = partial_of(&target).ok_or(StoreError::Io(io::ErrorKind::InvalidInput))?;
    let mut file = claim(&partial, kept.is_some()).map_err(|error| StoreError::Io(error.kind()))?;
    let written = write(&mut file, bytes, kept.as_ref());
    let taken = written.and_then(|()| fs::rename(&partial, &target));
    if let Err(error) = taken {
        // Nothing has the target's name yet; what was there is as it was.
        let _ = fs::remove_file(&partial);
        return Err(StoreError::Io(error.kind()));
    }
    drop(file);
    // The name is on the disk once its folder is. A folder that cannot be opened for
    // that leaves the file replaced all the same.
    if let Ok(folder) = File::open(folder_of(&target)) {
        let _ = folder.sync_all();
    }
    Ok(())
}

/// The file a name leads to through every link, whether or not anything is kept there
/// yet.
fn led_to(path: &Path) -> io::Result<PathBuf> {
    let mut at = path.to_path_buf();
    for _ in 0..MOST_LINKS {
        match fs::symlink_metadata(&at) {
            Ok(found) if found.file_type().is_symlink() => {
                let to = fs::read_link(&at)?;
                at = folder_of(&at).join(to);
            }
            Ok(_) => return Ok(at),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(at),
            Err(error) => return Err(error),
        }
    }
    // Links that lead round in a circle: the system says so in its own way.
    fs::canonicalize(path)
}

/// The folder a name is in: the current one for a name with no folder.
pub(crate) fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    }
}

/// The partial file of a target: beside it, hidden, and named after it.
pub(crate) fn partial_of(target: &Path) -> Option<PathBuf> {
    let mut partial = OsString::from(".");
    partial.push(target.file_name()?);
    partial.push(".partial");
    Some(target.with_file_name(partial))
}

/// A new, empty partial file, held by this write until it is dropped, and private when
/// it is to take the place of a file. One that nothing holds is cleared first; one that
/// another write holds is left to it, and this write is refused.
pub(crate) fn claim(partial: &Path, private: bool) -> io::Result<File> {
    let busy = || io::Error::from(io::ErrorKind::ResourceBusy);
    for _ in 0..CLAIMS {
        match create(partial, private) {
            // Another write may clear it before it is held; then it is made again.
            Ok(made) if held(&made)? && is_at(&made, partial)? => return Ok(made),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if fs::symlink_metadata(partial)?.file_type().is_symlink() {
                    // No write makes a link; whatever left one there holds nothing.
                    fs::remove_file(partial)?;
                    continue;
                }
                let left = match File::open(partial) {
                    Ok(left) => left,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error),
                };
                if !held(&left)? {
                    return Err(busy());
                }
                if is_at(&left, partial)? {
                    fs::remove_file(partial)?;
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(busy())
}

fn create(partial: &Path, private: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    options.open(partial)
}

/// Holds a file for this write, unless another holds it.
fn held(file: &File) -> io::Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Unsupported => Ok(true),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Whether a name is on a file that is open.
fn is_at(file: &File, name: &Path) -> io::Result<bool> {
    let named = match fs::symlink_metadata(name) {
        Ok(named) => named,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let open = file.metadata()?;
        Ok((open.dev(), open.ino()) == (named.dev(), named.ino()))
    }
    // A system that does not say which file a name is on: the name is taken to be on
    // the file it was opened by.
    #[cfg(not(unix))]
    {
        let _ = (file, named);
        Ok(true)
    }
}

fn write(file: &mut File, bytes: &[u8], kept: Option<&Metadata>) -> io::Result<()> {
    file.write_all(bytes)?;
    if let Some(kept) = kept {
        file.set_permissions(kept.permissions())?;
    }
    file.sync_all()
}
