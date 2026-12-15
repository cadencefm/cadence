//! A file read no further than its cap, and a file replaced wholly or not at all.

use cadence_model::store::StoreError;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

/// How many links are followed from a name before it is taken to lead round in a
/// circle.
const MOST_LINKS: usize = 32;

/// How many names a write tries for its new file, each taken only where nothing has it.
const NAMES: usize = 64;

/// The count the store's own new files are numbered by in this process.
static NUMBERED: AtomicU64 = AtomicU64::new(0);

fn failed<W>(error: &io::Error) -> StoreError<W> {
    match error.kind() {
        io::ErrorKind::NotFound => StoreError::Missing,
        kind => StoreError::Io(kind),
    }
}

/// Everything kept at `path`, which is a file of no more than `cap` bytes.
///
/// Only a file is opened. A folder, a pipe or a device is refused as it is found,
/// since opening one may wait without end on whatever is at its other side.
pub(crate) fn read<W>(path: &Path, cap: u64) -> Result<Vec<u8>, StoreError<W>> {
    let found = fs::metadata(path).map_err(|error| failed(&error))?;
    if !found.is_file() {
        return Err(StoreError::Io(io::ErrorKind::InvalidInput));
    }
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

/// Puts `bytes` at `path` in the place of anything kept there, wholly or not at all,
/// when a read capped at `cap` would read them back.
///
/// They are written to a new file of the store's own in the target's folder, which
/// takes the target's name only once all of them are on the disk.
///
/// - What a read capped at `cap` would refuse is refused as too large, before anything
///   is written.
/// - A link at `path` is followed wherever it leads, whether or not anything is kept
///   there yet: what it names is written, and the link stays a link.
/// - A file this user may not write is refused as read-only, as the system answers
///   when asked to open it for writing.
/// - The new file is never readable by more than the file it becomes: in the place of a
///   file it is private until it has that file's permissions, and as a new file it has
///   the permissions a new file has.
/// - The new file has a name of the store's own, taken only where nothing has it, so
///   nothing else beside the target is opened, changed or removed. A write that fails
///   removes its own new file and nothing else. Two writes of one target each leave it
///   whole, and the one that finishes later is what is kept.
///
/// What this gives up:
///
/// - A write stopped part way, as when the process is killed, leaves its own hidden
///   file behind.
/// - What takes the target's place is a new file: the target's other hard links keep
///   what was there, and its owner and extended attributes are not carried over.
/// - Where files have no Unix permissions, the new file has what its folder gives a new
///   file until it takes the target's.
/// - Where a folder cannot be opened, as on Windows, the folder is not synced, and the
///   new name is on the disk when the system puts it there.
pub(crate) fn replace<W>(path: &Path, bytes: &[u8], cap: u64) -> Result<(), StoreError<W>> {
    let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if length > cap {
        return Err(StoreError::TooLarge);
    }
    let stopped = |error: io::Error| StoreError::Io(error.kind());
    let target = led_to(path).map_err(stopped)?;
    let kept = kept_at(&target)?;
    let folder = folder_of(&target);
    let (own, mut file) = create_own(folder, kept.is_some(), numbers()).map_err(stopped)?;
    let written = write(&mut file, bytes, kept.as_ref());
    drop(file);
    let taken = written.and_then(|()| fs::rename(&own, &target));
    if let Err(error) = taken {
        // Nothing has the target's name yet; what was there is as it was.
        let _ = fs::remove_file(&own);
        return Err(stopped(error));
    }
    // The name is on the disk once its folder is. A folder that cannot be opened for
    // that leaves the file replaced all the same.
    if let Ok(folder) = File::open(folder) {
        let _ = folder.sync_all();
    }
    Ok(())
}

/// What is kept at a target, when anything is. A file this user may not write is
/// refused, as the system answers when asked to open it for writing; anything that is
/// not a file is not asked, since opening it may wait on it as a pipe does, and the
/// rename says whether it can be replaced.
fn kept_at<W>(target: &Path) -> Result<Option<Metadata>, StoreError<W>> {
    let kept = match fs::metadata(target) {
        Ok(kept) => kept,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(StoreError::Io(error.kind())),
    };
    if kept.is_file() {
        match OpenOptions::new().write(true).open(target) {
            Ok(_) => {}
            Err(error) if refuses_writing(error.kind()) => return Err(StoreError::ReadOnly),
            Err(error) => return Err(StoreError::Io(error.kind())),
        }
    }
    Ok(Some(kept))
}

/// Whether the system says a file may not be written.
fn refuses_writing(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    )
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

/// Numbers no write in this process has named a file by.
fn numbers() -> impl Iterator<Item = u64> {
    std::iter::repeat_with(|| NUMBERED.fetch_add(1, Ordering::Relaxed))
}

/// The name of the store's own new file numbered `number`: hidden, short, and the same
/// whatever the file is to become.
pub(crate) fn own_name(number: u64) -> String {
    format!(".cadence-{:x}-{number:x}.tmp", process::id())
}

/// A new file of the store's own in `folder`, under the first name of `numbers` that
/// nothing has, and private when `private`. A name that something has is passed over,
/// and what has it is not opened.
pub(crate) fn create_own(
    folder: &Path,
    private: bool,
    numbers: impl IntoIterator<Item = u64>,
) -> io::Result<(PathBuf, File)> {
    for number in numbers.into_iter().take(NAMES) {
        let own = folder.join(own_name(number));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        match options.open(&own) {
            Ok(file) => return Ok((own, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Writes all of `bytes`, gives the file what may be done with the file it is to take
/// the place of, and only then puts both on the disk, so that what takes the target's
/// name is whole in what it holds and in who may read it.
fn write(file: &mut File, bytes: &[u8], kept: Option<&Metadata>) -> io::Result<()> {
    file.write_all(bytes)?;
    if let Some(kept) = kept {
        file.set_permissions(kept.permissions())?;
    }
    file.sync_all()
}
