//! The session's folder: where an editor's control socket is, kept from other users.
//!
//! The folder is made accessible by its owner alone (`0700`), and an editor refuses
//! one that it does not own or that others may read or write in, since whoever can
//! access it could inspect or replace the socket. One editor at a time holds the
//! folder, by a lock on a file in it; the socket of an editor that is gone is
//! replaced, and a live one is never touched.

use super::Unopened;
use std::ffi::OsStr;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

/// The socket's name in the folder.
const SOCKET: &str = "control.sock";

/// The lock's name in the folder.
const LOCK: &str = "control.lock";

/// The longest path a socket may have, in bytes: what the smallest address a Unix
/// socket has room for holds, on macOS, less the zero that ends it.
pub(crate) const MAX_SOCKET_PATH: usize = 103;

/// The folder a session is in when none is named: the user's runtime folder, where
/// the system names one, else a folder of the user's own among temporary files.
pub fn default(runtime: Option<&OsStr>, temporary: &Path, user: u32) -> PathBuf {
    match runtime
        .map(Path::new)
        .filter(|runtime| runtime.is_absolute())
    {
        Some(runtime) => runtime.join("cadence"),
        None => temporary.join(format!("cadence-{user}")),
    }
}

/// The folder a session is in when none is named, for the user running the program.
pub fn default_here() -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR");
    let user = rustix::process::geteuid().as_raw();
    default(runtime.as_deref(), &std::env::temp_dir(), user)
}

/// Where the socket of the session in `folder` is.
pub fn socket(folder: &Path) -> PathBuf {
    folder.join(SOCKET)
}

/// A folder held by this editor.
pub struct Held {
    /// Where the socket goes, which is free.
    pub socket: PathBuf,
    /// Held for as long as the editor listens; dropped, the folder is free.
    _lock: File,
}

/// Makes the folder where it is not, checks that it is the user's own, takes it, and
/// clears the socket of an editor that is gone.
pub fn hold(folder: &Path) -> Result<Held, Unopened> {
    let at = |error: io::Error| Unopened::Folder {
        folder: folder.to_owned(),
        error: error.kind(),
    };
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .map_err(at)?;
    let folder = fs::canonicalize(folder).map_err(at)?;
    let found = fs::symlink_metadata(&folder).map_err(at)?;
    let user = rustix::process::geteuid().as_raw();
    if !found.is_dir() || found.uid() != user || found.mode() & 0o077 != 0 {
        return Err(Unopened::Unsafe { folder });
    }
    let socket = socket(&folder);
    if socket.as_os_str().len() > MAX_SOCKET_PATH {
        let limit = MAX_SOCKET_PATH;
        return Err(Unopened::TooLong { socket, limit });
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(folder.join(LOCK))
        .map_err(at)?;
    match rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => {}
        Err(rustix::io::Errno::WOULDBLOCK) => return Err(Unopened::Busy { socket }),
        Err(error) => return Err(at(error.into())),
    }
    clear(&socket)?;
    Ok(Held {
        socket,
        _lock: lock,
    })
}

/// Removes the socket of an editor that is gone. A socket something answers on is
/// another's, and anything else in its place is not the editor's to remove.
fn clear(socket: &Path) -> Result<(), Unopened> {
    let found = match fs::symlink_metadata(socket) {
        Ok(found) => found,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            let (socket, error) = (socket.to_owned(), error.kind());
            return Err(Unopened::Socket { socket, error });
        }
    };
    if !found.file_type().is_socket() {
        return Err(Unopened::Occupied {
            socket: socket.to_owned(),
        });
    }
    if UnixStream::connect(socket).is_ok() {
        return Err(Unopened::Busy {
            socket: socket.to_owned(),
        });
    }
    fs::remove_file(socket).map_err(|error| Unopened::Socket {
        socket: socket.to_owned(),
        error: error.kind(),
    })
}

/// Makes a socket that only its owner can connect to.
pub fn private(socket: &Path) -> io::Result<()> {
    fs::set_permissions(socket, fs::Permissions::from_mode(0o600))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_in_the_runtime_folder_where_there_is_one_and_else_the_users_own() {
        let temporary = Path::new("/tmp");
        let runtime = OsStr::new("/run/user/501");
        let folder = default(Some(runtime), temporary, 501);
        assert_eq!(folder, Path::new("/run/user/501/cadence"));
        assert_eq!(default(None, temporary, 501), Path::new("/tmp/cadence-501"));
        let relative = OsStr::new("run");
        assert_eq!(
            default(Some(relative), temporary, 7),
            Path::new("/tmp/cadence-7")
        );
        assert_eq!(
            default(Some(OsStr::new("")), temporary, 7),
            Path::new("/tmp/cadence-7")
        );
    }

    #[test]
    fn a_folder_is_made_for_its_owner_alone_and_one_others_may_write_in_is_refused() {
        let Ok(temporary) = tempfile::tempdir() else {
            panic!("a temporary folder");
        };
        let folder = temporary.path().join("a").join("session");
        let held = hold(&folder).map_err(|why| why.to_string());
        assert!(held.is_ok(), "{held:?}", held = held.as_ref().err());
        let mode = fs::metadata(&folder).map(|found| found.mode() & 0o777).ok();
        assert_eq!(mode, Some(0o700));
        drop(held);

        let open = temporary.path().join("open");
        fs::create_dir(&open).ok();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o777)).ok();
        assert!(matches!(hold(&open), Err(Unopened::Unsafe { .. })));
        fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).ok();
        assert!(matches!(hold(&open), Err(Unopened::Unsafe { .. })));
        fs::set_permissions(&open, fs::Permissions::from_mode(0o750)).ok();
        assert!(matches!(hold(&open), Err(Unopened::Unsafe { .. })));
    }

    fn private_tempdir() -> tempfile::TempDir {
        let Ok(temporary) = tempfile::tempdir() else {
            panic!("a temporary folder");
        };
        fs::set_permissions(temporary.path(), fs::Permissions::from_mode(0o700)).ok();
        temporary
    }

    #[test]
    fn a_folder_is_held_by_one_editor_at_a_time() {
        let temporary = private_tempdir();
        let first = hold(temporary.path());
        assert!(first.is_ok());
        assert!(matches!(hold(temporary.path()), Err(Unopened::Busy { .. })));
        drop(first);
        assert!(hold(temporary.path()).is_ok());
    }

    #[test]
    fn what_is_not_a_socket_in_the_sockets_place_is_left_alone() {
        let temporary = private_tempdir();
        let socket = socket(temporary.path());
        fs::write(&socket, b"mine").ok();
        assert!(matches!(
            hold(temporary.path()),
            Err(Unopened::Occupied { .. })
        ));
        assert_eq!(fs::read(&socket).ok().as_deref(), Some(&b"mine"[..]));
    }

    #[test]
    fn a_socket_path_longer_than_an_address_holds_is_refused() {
        let temporary = private_tempdir();
        let deep = temporary.path().join("x".repeat(MAX_SOCKET_PATH));
        assert!(matches!(hold(&deep), Err(Unopened::TooLong { .. })));
    }

    #[test]
    fn a_stale_socket_is_cleared_and_a_live_one_is_refused_untouched() {
        use std::os::unix::net::UnixListener;

        let temporary = private_tempdir();
        let path = socket(temporary.path());
        let live = UnixListener::bind(&path).expect("bind live socket");
        assert!(matches!(hold(temporary.path()), Err(Unopened::Busy { .. })));
        assert!(path.exists());
        assert!(UnixStream::connect(&path).is_ok());

        drop(live);
        assert!(path.exists());
        let held = hold(temporary.path()).expect("stale socket is cleared");
        assert!(!held.socket.exists());
    }
}
