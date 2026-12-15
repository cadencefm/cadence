//! A file read no further than its cap, and a file replaced wholly or not at all.

use cadence_model::store::StoreError;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

/// How many links a write follows one by one from the name it is given. A name that
/// leads through more is resolved by the system instead, which follows only as many as
/// it allows (32 on macOS, 40 on Linux) and only to something that is there, so a
/// chain longer than this to nothing yet, or longer than the system follows, is
/// refused as the system answers.
const MOST_LINKS: usize = 32;

/// How many names a write tries for its new file. When something has every one of
/// them, the write is refused as the last was, with `AlreadyExists`, and nothing is
/// written.
const NAMES: usize = 64;

/// The most a read takes from a file at a time.
const CHUNK: usize = 64 * 1024;

/// The bits of a Unix mode that give a file's group anything: reading, writing and
/// running it, and running it as the group.
#[cfg(unix)]
const GROUP: u32 = 0o2070;

/// The bit of a Unix mode that runs a file as its owner.
#[cfg(unix)]
const AS_OWNER: u32 = 0o4000;

/// The count the store's own new files are numbered by in this process.
static NUMBERED: AtomicU64 = AtomicU64::new(0);

/// Why a name could not be asked about or opened. What the system refuses to open as
/// it would a file is not one: on Unix a device with nothing behind it, or a socket
/// (`ENXIO` on Linux, `EOPNOTSUPP` on macOS).
fn failed<W>(error: &io::Error) -> StoreError<W> {
    #[cfg(unix)]
    {
        use rustix::io::Errno;
        let refused = [Errno::NXIO, Errno::OPNOTSUPP].map(Errno::raw_os_error);
        if error
            .raw_os_error()
            .is_some_and(|raw| refused.contains(&raw))
        {
            return StoreError::NotAFile;
        }
    }
    match error.kind() {
        io::ErrorKind::NotFound => StoreError::Missing,
        kind => StoreError::Io(kind),
    }
}

/// Everything kept at `path`, which is a file of no more than `cap` bytes.
///
/// Only a file is read. What is kept there is asked about by its name first, and a
/// folder, a pipe, a socket or a device is refused as [`StoreError::NotAFile`] without
/// being opened. What is then opened is asked again, and refused the same way when
/// something that is not a file was put there in between. On Windows, asking what is
/// kept at a name opens it.
pub(crate) fn read<W>(path: &Path, cap: u64) -> Result<Vec<u8>, StoreError<W>> {
    look(path)?;
    let (file, found) = open_file(path)?;
    bounded(file, found.len(), cap)
}

/// What is kept at `path`, through every link, when it is a file, asked of its name
/// without opening it.
fn look<W>(path: &Path) -> Result<Metadata, StoreError<W>> {
    let found = fs::metadata(path).map_err(|error| failed(&error))?;
    if found.is_file() {
        Ok(found)
    } else {
        Err(StoreError::NotAFile)
    }
}

/// The file at `path`, opened to be read, and what the opened file says it is. What
/// was opened and is not a file is refused.
///
/// On Unix it is opened without waiting, as opening a pipe with nothing at its other
/// end would wait, and without making a terminal the program's own; once it is known
/// to be a file, it is read waiting as any file is read.
fn open_file<W>(path: &Path) -> Result<(File, Metadata), StoreError<W>> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{open, Mode, OFlags};
        let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
        let opened = open(path, flags, Mode::empty());
        File::from(opened.map_err(|errno| failed(&errno.into()))?)
    };
    #[cfg(not(unix))]
    let file = File::open(path).map_err(|error| failed(&error))?;
    let found = file.metadata().map_err(|error| failed(&error))?;
    if !found.is_file() {
        return Err(StoreError::NotAFile);
    }
    #[cfg(unix)]
    {
        use rustix::fs::{fcntl_getfl, fcntl_setfl, OFlags};
        let flags = fcntl_getfl(&file).map_err(|errno| failed(&errno.into()))?;
        let waiting = fcntl_setfl(&file, flags - OFlags::NONBLOCK);
        waiting.map_err(|errno| failed(&errno.into()))?;
    }
    Ok((file, found))
}

/// Everything `source` gives, when that is no more than `cap` bytes; `stated` is how
/// many it says it holds.
///
/// What states more than `cap` is refused before anything is taken from it. What gives
/// more than it stated is read whole while it stays within `cap`, and refused once it
/// passes it, so a read is never cut short. No more than `cap` and one byte is taken
/// or held: the buffer is as long as `stated` to begin with, and grows by doubling no
/// further than that.
fn bounded<W>(source: impl Read, stated: u64, cap: u64) -> Result<Vec<u8>, StoreError<W>> {
    if stated > cap {
        return Err(StoreError::TooLarge);
    }
    let room = cap.saturating_add(1);
    let most = usize::try_from(room).unwrap_or(usize::MAX);
    let unheld = |_| StoreError::Io(io::ErrorKind::OutOfMemory);
    let mut bytes = Vec::new();
    let first = usize::try_from(stated).map_or(most, |stated| stated.min(most));
    bytes.try_reserve_exact(first).map_err(unheld)?;
    let mut source = source.take(room);
    let mut chunk = [0; CHUNK];
    loop {
        let given = match source.read(&mut chunk) {
            Ok(0) => break,
            Ok(given) => given,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(StoreError::Io(error.kind())),
        };
        let given = chunk.get(..given);
        let given = given.ok_or(StoreError::Io(io::ErrorKind::InvalidData))?;
        let wanted = bytes.len().saturating_add(given.len());
        if wanted > bytes.capacity() {
            let grown = bytes.capacity().saturating_mul(2).min(most).max(wanted);
            bytes
                .try_reserve_exact(grown - bytes.len())
                .map_err(unheld)?;
        }
        bytes.extend_from_slice(given);
    }
    if u64::try_from(bytes.len()).map_or(true, |read| read > cap) {
        return Err(StoreError::TooLarge);
    }
    Ok(bytes)
}

/// Puts `bytes` at `path` in the place of anything kept there, wholly or not at all,
/// when they are no more than a read capped at `cap` takes.
///
/// They are written to a new file of the store's own in the target's folder, which
/// takes the target's name only once all of them are on the disk.
///
/// - More bytes than `cap` are refused as too large, before anything is written. Only
///   their length is asked; what they hold is the caller's.
/// - A link at `path` is followed wherever it leads, whether or not anything is kept
///   there yet: what it names is written, in the folder that holds it, and the link
///   stays a link.
/// - What is kept at the target and is not a file is refused as
///   [`StoreError::NotAFile`] and left as it is, without being opened. That is asked
///   once, before anything is written: what is put in the target's place between then
///   and the rename is replaced like any other file, since the rename is the one act.
/// - A file this user may not write is refused as read-only, as the system answers
///   when asked whether it may be written, which opens nothing: on Unix by the
///   effective user and group, on Windows by the file's read-only attribute.
/// - A file is never readable by more after a save than before it, and never runs as
///   anyone it did not. The new file is private until it has what may be done with the
///   file it takes the place of. On Unix it takes that file's group and then its mode;
///   where the group cannot be given, as when this user is not in it, the new file
///   keeps the group it was made with and that group is given nothing, and where the
///   file was another user's, the new file does not run as its owner. As a new file,
///   it has the permissions a new file has.
/// - The new file has a name of the store's own, taken only where nothing has it, so
///   nothing else beside the target is opened, changed or removed. A write that fails
///   removes its own new file and nothing else, and leaves the target as it was. Two
///   writes of one target each leave it whole, and the one that finishes later is what
///   is kept.
///
/// What this gives up:
///
/// - A write stopped part way, as when the process is killed, leaves its own new file
///   behind.
/// - What takes the target's place is a new file, owned by whoever saves it. The
///   target's other hard links keep what was there. Only its permissions are carried:
///   on Unix its mode, the setuid, setgid and sticky bits with it, and its group, as
///   above; on Windows its attributes (read-only, hidden, system, archive) as one word.
///   Nothing else is: not its owner; on macOS not its access control list, its file
///   flags (hidden, locked and the rest), its extended attributes or its creation
///   date; on Linux not its extended attributes, so neither its access control list
///   nor its security label; on Windows not its security descriptor. The new file has
///   what its folder gives a new file of each of those.
/// - Where files have no Unix permissions, the new file has what its folder gives a
///   new file until it takes the target's attributes.
/// - Once the new file has the target's name, the folder is synced so that the name is
///   on the disk. A folder that cannot be opened, as on Windows, is not synced, and a
///   sync that fails is not reported: the save stands and is whole, and may not outlast
///   a loss of power.
pub(crate) fn replace<W>(path: &Path, bytes: &[u8], cap: u64) -> Result<(), StoreError<W>> {
    replace_by(path, bytes, cap, write)
}

/// [`replace`], with `write` the step that fills the new file and gives it what may be
/// done with the file it takes the place of.
fn replace_by<W>(
    path: &Path,
    bytes: &[u8],
    cap: u64,
    write: impl FnOnce(&mut File, &[u8], Option<&Metadata>) -> io::Result<()>,
) -> Result<(), StoreError<W>> {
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
    if let Ok(folder) = File::open(folder) {
        let _ = folder.sync_all();
    }
    Ok(())
}

/// What is kept at a target, when anything is: a file this user may write.
fn kept_at<W>(target: &Path) -> Result<Option<Metadata>, StoreError<W>> {
    match look(target) {
        Ok(kept) => writable(target, kept),
        Err(StoreError::Missing) => Ok(None),
        Err(refused) => Err(refused),
    }
}

/// The file `kept` at a target, when the system says it may be written. A file this
/// user may not write is refused as read-only, and a target gone by the time it is
/// asked about is not there.
fn writable<W>(target: &Path, kept: Metadata) -> Result<Option<Metadata>, StoreError<W>> {
    match may_write(target, &kept) {
        Ok(()) => Ok(Some(kept)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) if refuses_writing(error.kind()) => Err(StoreError::ReadOnly),
        Err(error) => Err(StoreError::Io(error.kind())),
    }
}

/// Whether this user may write the file at `target`, asked of the system by the
/// effective user and group, without opening it.
#[cfg(unix)]
fn may_write(target: &Path, _: &Metadata) -> io::Result<()> {
    use rustix::fs::{accessat, Access, AtFlags, CWD};
    accessat(CWD, target, Access::WRITE_OK, AtFlags::EACCESS).map_err(io::Error::from)
}

/// Whether the file `kept` may be written, as its read-only attribute says.
#[cfg(not(unix))]
fn may_write(_: &Path, kept: &Metadata) -> io::Result<()> {
    if kept.permissions().readonly() {
        Err(io::ErrorKind::PermissionDenied.into())
    } else {
        Ok(())
    }
}

/// Whether the system says a file may not be written.
fn refuses_writing(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    )
}

/// The file a name leads to through every link, whether or not anything is kept there
/// yet. A link's own name is followed from the folder the link is in.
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
    fs::canonicalize(path)
}

/// The folder a name is in: the current one for a name with no folder. A root is in no
/// folder and is given the current one too; nothing the store writes is a root, since
/// a root is a folder.
fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    }
}

/// Numbers no write in this process has named a file by.
fn numbers() -> impl Iterator<Item = u64> {
    std::iter::repeat_with(|| NUMBERED.fetch_add(1, Ordering::Relaxed))
}

/// The name of the store's own new file numbered `number`: the same whatever the file
/// is to become, naming the process that made it, and beginning with a dot, so that a
/// Unix file browser does not show it.
fn own_name(number: u64) -> String {
    format!(".cadence-{:x}-{number:x}.tmp", process::id())
}

/// A new file of the store's own in `folder`, under the first of [`NAMES`] names from
/// `numbers` that nothing has, and private when `private`. A name that something has
/// is passed over, and what has it is not opened.
fn create_own(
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

/// Fills the new file with `bytes`, gives it what may be done with the file it is to
/// take the place of, as far as [`replace`] carries it, and only then puts both on the
/// disk, so that what takes the target's name holds all of `bytes` and has the
/// permissions it is given.
fn write(file: &mut File, bytes: &[u8], kept: Option<&Metadata>) -> io::Result<()> {
    fill(file, bytes)?;
    if let Some(kept) = kept {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            give(file, kept.mode(), kept.uid(), kept.gid())?;
        }
        #[cfg(not(unix))]
        file.set_permissions(kept.permissions())?;
    }
    file.sync_all()
}

/// Writes all of `bytes`, however few the disk takes at a time. A disk that stops
/// taking them fails the write.
fn fill(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    out.write_all(bytes)
}

/// Gives a file the `group` and then the `mode` of the file it takes the place of,
/// whose owner was `owner`. Where the group cannot be given, the file keeps the group
/// it has and that group is given nothing. Where its own owner is not `owner`, as when
/// whoever saves wrote someone else's file through its group, it does not run as its
/// owner, since that is now whoever saved it.
#[cfg(unix)]
fn give(file: &File, mode: u32, owner: u32, group: u32) -> io::Result<()> {
    use std::os::unix::fs::{fchown, MetadataExt, PermissionsExt};
    let mode = match fchown(file, None, Some(group)) {
        Ok(()) => mode,
        Err(_) => mode & !GROUP,
    };
    let mode = if file.metadata()?.uid() == owner {
        mode
    } else {
        mode & !AS_OWNER
    };
    file.set_permissions(fs::Permissions::from_mode(mode & 0o7777))
}

#[cfg(test)]
mod tests;
