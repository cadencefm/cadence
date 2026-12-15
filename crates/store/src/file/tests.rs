use super::*;
use crate::tests::names;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::io::ErrorKind;
use tempfile::TempDir;

/// The heap of this crate's whole test binary, which every test asks through. It
/// records the most it is asked for at once only on a thread inside [`most_asked`].
struct Watched;

#[global_allocator]
static WATCHED: Watched = Watched;

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static MOST_ASKED: Cell<usize> = const { Cell::new(0) };
}

fn asked(size: usize) {
    if WATCHING.try_with(Cell::get).unwrap_or(false) {
        let _ = MOST_ASKED.try_with(|most| most.set(most.get().max(size)));
    }
}

unsafe impl GlobalAlloc for Watched {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        asked(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        asked(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        asked(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
}

/// What `run` gives, and the most it asked the heap for at once.
fn most_asked<T>(run: impl FnOnce() -> T) -> (T, usize) {
    MOST_ASKED.with(|most| most.set(0));
    WATCHING.with(|watching| watching.set(true));
    let given = run();
    WATCHING.with(|watching| watching.set(false));
    (given, MOST_ASKED.with(Cell::get))
}

/// Bytes that a source gives, as a file gives them.
struct Source {
    /// How many it gives in all; without end when `None`.
    gives: Option<u64>,
    /// The most it gives at a time.
    at_once: usize,
    /// Whether its next read is stopped by a signal before it gives anything.
    interrupted: bool,
    /// How many it has given.
    given: u64,
}

impl Source {
    /// A source of `gives` bytes.
    fn of(gives: u64) -> Self {
        Source {
            gives: Some(gives),
            at_once: usize::MAX,
            interrupted: false,
            given: 0,
        }
    }

    /// A source that never runs out.
    fn endless() -> Self {
        Source {
            gives: None,
            at_once: usize::MAX,
            interrupted: false,
            given: 0,
        }
    }
}

/// Past this, a source that never runs out stops the read that is still taking from
/// it, so that a read without a bound fails rather than filling the memory.
const UNBOUNDED: u64 = 1 << 26;

impl Read for Source {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.given > UNBOUNDED {
            return Err(ErrorKind::Other.into());
        }
        if std::mem::take(&mut self.interrupted) {
            return Err(ErrorKind::Interrupted.into());
        }
        let left = self.gives.map_or(u64::MAX, |gives| gives - self.given);
        let left = usize::try_from(left).unwrap_or(usize::MAX);
        let count = into.len().min(self.at_once).min(left);
        into[..count].fill(b'x');
        self.given += count as u64;
        Ok(count)
    }
}

/// What a read capped at `cap` makes of `source`, stated `stated` long, and the most it
/// asked the heap for at once.
fn bounded_from(
    source: &mut Source,
    stated: u64,
    cap: u64,
) -> (Result<usize, StoreError<()>>, usize) {
    let (read, most) = most_asked(|| bounded::<()>(&mut *source, stated, cap));
    (read.map(|bytes| bytes.len()), most)
}

const CAP: u64 = 100_000;

#[test]
fn a_source_of_the_cap_is_read_whole_and_of_one_byte_more_is_refused() {
    let (read, most) = bounded_from(&mut Source::of(CAP), CAP, CAP);
    assert_eq!(read, Ok(100_000));
    assert!(most <= 100_001, "{most}");
    let mut over = Source::of(CAP + 1);
    let (read, most) = bounded_from(&mut over, CAP, CAP);
    assert_eq!(read, Err(StoreError::TooLarge));
    assert!(most <= 100_001, "{most}");
    assert!(over.given <= CAP + 1, "{}", over.given);
}

#[test]
fn what_states_more_than_the_cap_is_refused_before_anything_is_taken_from_it() {
    let mut long = Source::of(CAP + 1);
    let (read, most) = bounded_from(&mut long, CAP + 1, CAP);
    assert_eq!(read, Err(StoreError::TooLarge));
    assert_eq!((long.given, most), (0, 0));
}

#[test]
fn what_gives_more_than_it_stated_is_read_whole_within_the_cap_and_refused_past_it() {
    // Within the cap, all of it, however little it said.
    let (read, most) = bounded_from(&mut Source::of(CAP), 10, CAP);
    assert_eq!(read, Ok(100_000));
    assert!(most <= 100_001, "{most}");
    // Past the cap, none of it, and nothing held past the cap and one byte.
    let mut past = Source::of(CAP + 4096);
    let (read, most) = bounded_from(&mut past, 10, CAP);
    assert_eq!(read, Err(StoreError::TooLarge));
    assert!(most <= 100_001, "{most}");
    assert!(past.given <= CAP + 1, "{}", past.given);
}

#[test]
fn a_source_without_end_is_read_no_further_than_one_byte_past_the_cap() {
    let mut endless = Source::endless();
    let (read, most) = bounded_from(&mut endless, 0, CAP);
    assert_eq!(read, Err(StoreError::TooLarge));
    assert!(most <= 100_001, "{most}");
    assert!(endless.given <= CAP + 1, "{}", endless.given);
}

#[test]
fn a_source_as_long_as_it_says_is_held_in_exactly_its_length_however_it_gives_it() {
    for at_once in [usize::MAX, 1000, 7] {
        let mut source = Source::of(12_345);
        source.at_once = at_once;
        let (read, most) = most_asked(|| bounded::<()>(&mut source, 12_345, CAP));
        let read = read.unwrap();
        let held = (read.len(), read.capacity(), most);
        assert_eq!(held, (12_345, 12_345, 12_345), "{at_once} at a time");
    }
}

#[test]
fn a_read_stopped_by_a_signal_goes_on() {
    let mut interrupted = Source::of(1000);
    interrupted.interrupted = true;
    assert_eq!(
        bounded::<()>(&mut interrupted, 1000, CAP).map(|bytes| bytes.len()),
        Ok(1000)
    );
}

#[test]
fn a_file_that_states_it_is_longer_than_the_cap_is_refused_without_holding_any_of_it() {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("long");
    // A length with nothing written under it, so that its bytes cost nothing to keep.
    let cap = 1 << 20;
    File::create(&path).unwrap().set_len(cap + 1).unwrap();
    let (read, most) = most_asked(|| read::<()>(&path, cap));
    assert_eq!(read, Err(StoreError::TooLarge));
    assert!(most < 4096, "{most}");
}

#[test]
fn a_file_that_grows_after_it_says_how_long_it_is_is_read_whole_or_refused() {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("growing");
    let grow = |by: usize| {
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(&vec![b'b'; by]).unwrap();
    };
    fs::write(&path, vec![b'a'; 1000]).unwrap();
    let file = File::open(&path).unwrap();
    let stated = file.metadata().unwrap().len();
    grow(3000);
    let (read, most) = most_asked(|| bounded::<()>(&file, stated, 4000));
    assert_eq!(read.map(|bytes| bytes.len()), Ok(4000));
    assert!(most <= 4001, "{most}");

    let file = File::open(&path).unwrap();
    let stated = file.metadata().unwrap().len();
    grow(1);
    let (read, most) = most_asked(|| bounded::<()>(&file, stated, 4000));
    assert_eq!(read, Err(StoreError::TooLarge));
    assert!(most <= 4001, "{most}");
}

#[test]
fn a_folder_is_not_a_file_and_a_name_no_file_can_have_is_not_one_either() {
    let folder = TempDir::new().unwrap();
    assert_eq!(read::<()>(folder.path(), 64), Err(StoreError::NotAFile));
    let named = Path::new("song\0.json");
    assert_eq!(
        read::<()>(named, 64),
        Err(StoreError::Io(ErrorKind::InvalidInput))
    );
    assert_eq!(
        replace::<()>(folder.path(), b"{}", 64),
        Err(StoreError::NotAFile)
    );
    assert!(fs::metadata(folder.path()).unwrap().is_dir());
}

#[test]
fn what_a_read_would_refuse_is_not_written() {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("kept");
    fs::write(&path, b"kept").unwrap();
    let refused = replace::<()>(&path, b"eleven long", 10);
    assert_eq!(refused, Err(StoreError::TooLarge));
    assert_eq!(fs::read(&path).unwrap(), b"kept");
    assert_eq!(names(folder.path()), ["kept"]);
    assert_eq!(replace::<()>(&path, b"ten bytes.", 10), Ok(()));
    assert_eq!(read::<()>(&path, 10), Ok(b"ten bytes.".to_vec()));
}

#[test]
fn a_write_that_fails_leaves_the_target_as_it_was_and_nothing_beside_it() {
    let folder = TempDir::new().unwrap();
    let target = folder.path().join("song.json");
    fs::write(&target, b"what was there").unwrap();
    let part_way = |file: &mut File, bytes: &[u8], _: Option<&Metadata>| {
        fill(file, &bytes[..4])?;
        Err(ErrorKind::StorageFull.into())
    };
    let unpermitted = |file: &mut File, bytes: &[u8], _: Option<&Metadata>| {
        fill(file, bytes)?;
        Err(ErrorKind::PermissionDenied.into())
    };
    let written = replace_by::<()>(&target, b"what takes its place", 64, part_way);
    assert_eq!(written, Err(StoreError::Io(ErrorKind::StorageFull)));
    assert_eq!(fs::read(&target).unwrap(), b"what was there");
    assert_eq!(names(folder.path()), ["song.json"]);
    let written = replace_by::<()>(&target, b"what takes its place", 64, unpermitted);
    assert_eq!(written, Err(StoreError::Io(ErrorKind::PermissionDenied)));
    assert_eq!(fs::read(&target).unwrap(), b"what was there");
    assert_eq!(names(folder.path()), ["song.json"]);

    // Where nothing was there, nothing is.
    let fresh = folder.path().join("fresh.json");
    let written = replace_by::<()>(&fresh, b"what takes its place", 64, part_way);
    assert_eq!(written, Err(StoreError::Io(ErrorKind::StorageFull)));
    assert_eq!(names(folder.path()), ["song.json"]);

    // And the next write is whole.
    assert_eq!(replace::<()>(&target, b"next", 64), Ok(()));
    assert_eq!(fs::read(&target).unwrap(), b"next");
    assert_eq!(names(folder.path()), ["song.json"]);
}

#[test]
fn a_write_the_disk_takes_a_little_at_a_time_is_completed_and_one_it_stops_taking_fails() {
    struct Slow {
        taken: Vec<u8>,
        at_once: usize,
    }
    impl Write for Slow {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let count = bytes.len().min(self.at_once);
            self.taken.extend_from_slice(&bytes[..count]);
            Ok(count)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let bytes = b"all of what is written";
    let mut slow = Slow {
        taken: Vec::new(),
        at_once: 3,
    };
    assert!(fill(&mut slow, bytes).is_ok());
    assert_eq!(slow.taken, bytes);
    let mut full = Slow {
        taken: Vec::new(),
        at_once: 0,
    };
    let filled = fill(&mut full, bytes).map_err(|error| error.kind());
    assert_eq!(filled, Err(ErrorKind::WriteZero));
}

#[test]
fn a_write_opens_changes_and_removes_nothing_beside_its_target() {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("song.json");
    let beside = [
        // Another program's file, named after the target.
        ".song.json.theirs".to_owned(),
        own_name(0),
        own_name(1),
        format!(".cadence-{:x}-0.tmp", u32::MAX),
    ];
    for name in &beside {
        fs::write(folder.path().join(name), name).unwrap();
    }
    assert_eq!(replace::<()>(&path, b"first", 64), Ok(()));
    assert_eq!(replace::<()>(&path, b"second", 64), Ok(()));
    assert_eq!(read::<()>(&path, 64), Ok(b"second".to_vec()));
    for name in &beside {
        let kept = fs::read(folder.path().join(name)).unwrap();
        assert_eq!(kept, name.as_bytes());
    }
    let mut kept: Vec<_> = beside.into_iter().chain(["song.json".into()]).collect();
    kept.sort();
    assert_eq!(names(folder.path()), kept);
}

#[test]
fn a_write_takes_a_name_of_its_own_that_nothing_has() {
    let directory = TempDir::new().unwrap();
    let folder = directory.path();
    for number in [0, 1, 3] {
        fs::write(folder.join(own_name(number)), b"kept").unwrap();
    }
    let (own, made) = create_own(folder, false, 0..).unwrap();
    assert_eq!(own, folder.join(own_name(2)));
    assert_eq!(made.metadata().unwrap().len(), 0);
    for number in [0, 1, 3] {
        let kept = fs::read(folder.join(own_name(number))).unwrap();
        assert_eq!(kept, b"kept");
    }
    // A write with no name left to take is refused, and what has them is left as it is.
    let taken = create_own(folder, false, [0, 1, 3]).map(drop);
    assert_eq!(
        taken.map_err(|error| error.kind()),
        Err(ErrorKind::AlreadyExists)
    );
    assert_eq!(fs::read(folder.join(own_name(0))).unwrap(), b"kept");
}

#[test]
fn the_folder_of_a_name_with_none_is_the_current_one() {
    assert_eq!(folder_of(Path::new("song.json")), Path::new("."));
    assert_eq!(folder_of(Path::new("songs/song.json")), Path::new("songs"));
    assert_eq!(folder_of(Path::new("/song.json")), Path::new("/"));
}

#[test]
fn the_system_refusing_to_write_a_file_is_all_that_is_read_only() {
    assert!(refuses_writing(ErrorKind::PermissionDenied));
    assert!(refuses_writing(ErrorKind::ReadOnlyFilesystem));
    let others = [
        ErrorKind::NotFound,
        ErrorKind::IsADirectory,
        ErrorKind::WouldBlock,
        ErrorKind::StorageFull,
        ErrorKind::InvalidInput,
        ErrorKind::Other,
    ];
    for kind in others {
        assert!(!refuses_writing(kind), "{kind:?}");
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use rustix::fd::OwnedFd;
    use rustix::fs::OFlags;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{chown, symlink, FileTypeExt, MetadataExt, PermissionsExt};
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    /// Makes a pipe at `path`.
    fn make_pipe(path: &Path) {
        let name = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: `name` ends in a NUL and outlives the call, which only reads it.
        let made = unsafe { libc::mkfifo(name.as_ptr(), 0o600) };
        let error = io::Error::last_os_error();
        assert_eq!(made, 0, "a pipe could not be made at {path:?}: {error}");
    }

    /// Both ends of `pipe`, opened without waiting, so that whatever waits to open it
    /// opens it and stops waiting.
    fn both_ends(pipe: &Path) -> [rustix::io::Result<OwnedFd>; 2] {
        let without_waiting = OFlags::NONBLOCK | OFlags::CLOEXEC;
        let open = |end| rustix::fs::open(pipe, end | without_waiting, rustix::fs::Mode::empty());
        [open(OFlags::RDONLY), open(OFlags::WRONLY)]
    }

    /// What `run` gives on a thread of its own. When it has not finished within ten
    /// seconds, both ends of `pipe` are opened, so that whatever it waits on lets it go,
    /// and the test fails.
    fn promptly<T: Send + 'static>(pipe: &Path, run: impl FnOnce() -> T + Send + 'static) -> T {
        let (done, finished) = mpsc::channel();
        thread::spawn(move || done.send(run()));
        match finished.recv_timeout(Duration::from_secs(10)) {
            Ok(given) => given,
            Err(_) => {
                let ends = both_ends(pipe);
                thread::sleep(Duration::from_millis(100));
                drop(ends);
                let let_go = finished.recv_timeout(Duration::from_secs(10)).is_ok();
                panic!("{pipe:?} was waited on; let go when it was opened: {let_go}");
            }
        }
    }

    /// One who waits to open `pipe` for writing, or for reading, and says when it has.
    fn waiting_to_open(pipe: &Path, writing: bool) -> mpsc::Receiver<()> {
        let pipe = pipe.to_path_buf();
        let (opened, said) = mpsc::channel();
        thread::spawn(move || {
            let end = OpenOptions::new().write(writing).read(!writing).open(&pipe);
            let _ = opened.send(());
            drop(end);
        });
        // Long enough to be waiting before anything else opens the pipe.
        thread::sleep(Duration::from_millis(200));
        said
    }

    /// The groups this user is in.
    fn groups() -> Vec<u32> {
        let groups = rustix::process::getgroups().unwrap();
        groups
            .into_iter()
            .map(rustix::process::Gid::as_raw)
            .collect()
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o7777
    }

    fn is_link(path: &Path) -> bool {
        fs::symlink_metadata(path).unwrap().file_type().is_symlink()
    }

    #[test]
    fn what_is_not_a_file_is_neither_read_nor_written_and_nothing_waits_on_it() {
        let folder = TempDir::new().unwrap();
        let at = |name: &str| folder.path().join(name);
        let pipe = at("pipe.json");
        make_pipe(&pipe);
        fs::create_dir(at("folder.json")).unwrap();
        let _socket = UnixListener::bind(at("socket.json")).unwrap();
        let kinds = ["pipe.json", "folder.json", "socket.json"];
        for kind in kinds {
            symlink(kind, at(&format!("to-{kind}"))).unwrap();
        }
        let what = |path: &Path| {
            let found = fs::symlink_metadata(path).unwrap().file_type();
            (
                found.is_fifo(),
                found.is_dir(),
                found.is_socket(),
                found.is_symlink(),
            )
        };
        let before = names(folder.path());
        for name in kinds
            .into_iter()
            .map(String::from)
            .chain(kinds.map(|kind| format!("to-{kind}")))
        {
            let path = at(&name);
            let was = what(&path);
            let reading = path.clone();
            let read = promptly(&pipe, move || read::<()>(&reading, 64));
            assert_eq!(read, Err(StoreError::NotAFile), "{name}");
            let writing = path.clone();
            let written = promptly(&pipe, move || replace::<()>(&writing, b"{}", 64));
            assert_eq!(written, Err(StoreError::NotAFile), "{name}");
            assert_eq!(what(&path), was, "{name}");
        }
        assert_eq!(names(folder.path()), before);
    }

    #[test]
    fn a_pipe_is_not_opened_so_whoever_waits_at_its_other_end_still_waits() {
        let folder = TempDir::new().unwrap();
        let pipe = folder.path().join("song.json");
        make_pipe(&pipe);

        let writer = waiting_to_open(&pipe, true);
        let reading = pipe.clone();
        let read = promptly(&pipe, move || read::<()>(&reading, 64));
        assert_eq!(read, Err(StoreError::NotAFile));
        let opened = writer.recv_timeout(Duration::from_millis(300));
        assert!(opened.is_err(), "the pipe was opened to be read");
        let ends = both_ends(&pipe);
        writer.recv_timeout(Duration::from_secs(10)).unwrap();
        drop(ends);

        let reader = waiting_to_open(&pipe, false);
        let writing = pipe.clone();
        let written = promptly(&pipe, move || replace::<()>(&writing, b"{}", 64));
        assert_eq!(written, Err(StoreError::NotAFile));
        let opened = reader.recv_timeout(Duration::from_millis(300));
        assert!(opened.is_err(), "the pipe was opened to be written");
        let ends = both_ends(&pipe);
        reader.recv_timeout(Duration::from_secs(10)).unwrap();
        drop(ends);
        assert!(fs::symlink_metadata(&pipe).unwrap().file_type().is_fifo());
    }

    #[test]
    fn whether_a_file_may_be_written_is_asked_without_opening_it() {
        let folder = TempDir::new().unwrap();
        let pipe = folder.path().join("song.json");
        make_pipe(&pipe);
        let found = fs::metadata(&pipe).unwrap();
        let reader = waiting_to_open(&pipe, false);
        let asked = pipe.clone();
        let writable = promptly(&pipe, move || {
            may_write(&asked, &found).map_err(|error| error.kind())
        });
        assert_eq!(writable, Ok(()));
        let opened = reader.recv_timeout(Duration::from_millis(300));
        assert!(opened.is_err(), "the pipe was opened to be written");
        let ends = both_ends(&pipe);
        reader.recv_timeout(Duration::from_secs(10)).unwrap();
        drop(ends);
    }

    #[test]
    fn a_target_gone_by_the_time_it_is_asked_about_is_not_there_and_any_other_answer_is_kept() {
        let folder = TempDir::new().unwrap();
        let target = folder.path().join("song.json");
        fs::write(&target, b"kept").unwrap();
        let found = || fs::metadata(&target).unwrap();
        let under = writable::<()>(&target.join("song.json"), found());
        let under = under.map(|kept| kept.is_some());
        assert_eq!(under, Err(StoreError::Io(ErrorKind::NotADirectory)));
        let kept = found();
        fs::remove_file(&target).unwrap();
        let gone = writable::<()>(&target, kept);
        assert_eq!(gone.map(|kept| kept.is_some()), Ok(false));
    }

    #[test]
    fn a_file_once_known_to_be_one_is_read_as_any_file_is() {
        let folder = TempDir::new().unwrap();
        let path = folder.path().join("song.json");
        fs::write(&path, b"kept").unwrap();
        let (file, found) = open_file::<()>(&path).unwrap();
        assert!(found.is_file());
        let flags = rustix::fs::fcntl_getfl(&file).unwrap();
        assert!(!flags.contains(OFlags::NONBLOCK), "{flags:?}");
        // And a program this one starts is not handed it.
        let closing = rustix::io::fcntl_getfd(&file).unwrap();
        assert!(
            closing.contains(rustix::io::FdFlags::CLOEXEC),
            "{closing:?}"
        );
    }

    #[test]
    fn what_is_opened_and_is_not_a_file_is_refused_as_not_a_file() {
        let folder = TempDir::new().unwrap();
        let at = |name: &str| folder.path().join(name);
        let pipe = at("pipe.json");
        make_pipe(&pipe);
        fs::create_dir(at("folder.json")).unwrap();
        let _socket = UnixListener::bind(at("socket.json")).unwrap();
        for name in ["pipe.json", "folder.json", "socket.json"] {
            let path = at(name);
            let opened = promptly(&pipe, move || open_file::<()>(&path).map(drop));
            assert_eq!(opened, Err(StoreError::NotAFile), "{name}");
        }
    }

    #[test]
    fn a_file_is_read_through_every_link_to_it() {
        let folder = TempDir::new().unwrap();
        let songs = folder.path().join("songs");
        fs::create_dir(&songs).unwrap();
        fs::write(songs.join("song.json"), b"kept").unwrap();
        symlink("songs/song.json", folder.path().join("one")).unwrap();
        symlink("../one", songs.join("two")).unwrap();
        assert_eq!(read::<()>(&songs.join("two"), 64), Ok(b"kept".to_vec()));
    }

    #[test]
    fn a_save_through_links_across_folders_writes_what_they_lead_to_in_its_own_folder() {
        let folder = TempDir::new().unwrap();
        let (links, songs) = (folder.path().join("links"), folder.path().join("songs"));
        fs::create_dir(&links).unwrap();
        fs::create_dir(&songs).unwrap();
        // Each link is followed from its own folder, and what they lead to is not there
        // yet.
        symlink("../songs/two", links.join("one")).unwrap();
        symlink("song.json", songs.join("two")).unwrap();
        // A folder the new file cannot be made in holds only the link.
        fs::set_permissions(&links, fs::Permissions::from_mode(0o555)).unwrap();

        let saved = replace::<()>(&links.join("one"), b"first", 64);
        fs::set_permissions(&links, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(saved, Ok(()));
        assert_eq!(fs::read(songs.join("song.json")).unwrap(), b"first");
        assert_eq!(replace::<()>(&links.join("one"), b"second", 64), Ok(()));
        assert_eq!(fs::read(songs.join("song.json")).unwrap(), b"second");
        assert!(is_link(&links.join("one")) && is_link(&songs.join("two")));
        assert_eq!(names(&links), ["one"]);
        assert_eq!(names(&songs), ["song.json", "two"]);
    }

    #[test]
    fn a_chain_of_more_links_than_are_followed_one_by_one_is_never_broken() {
        let folder = TempDir::new().unwrap();
        let link = |number: usize| folder.path().join(format!("{number}"));
        let end = folder.path().join("end.json");
        symlink("end.json", link(0)).unwrap();
        let last = MOST_LINKS + 1;
        for number in 1..=last {
            symlink(format!("{}", number - 1), link(number)).unwrap();
        }
        for was in [Some(&b"old"[..]), None] {
            if let Some(was) = was {
                fs::write(&end, was).unwrap();
            }
            // The system follows as many as it allows; however many that is, what is
            // written is what the chain ends at, or nothing is.
            let saved = replace::<()>(&link(last), b"new", 64);
            let now = fs::read(&end).ok();
            match saved {
                Ok(()) => assert_eq!(now.as_deref(), Some(&b"new"[..])),
                Err(_) => assert_eq!(now.as_deref(), was),
            }
            assert!((0..=last).all(|number| is_link(&link(number))));
            let _ = fs::remove_file(&end);
        }
    }

    #[test]
    fn the_new_file_is_private_until_it_has_its_targets_permissions_and_otherwise_as_a_new_file_is()
    {
        let folder = TempDir::new().unwrap();
        let target = folder.path().join("song.json");
        let as_made = |file: &File| file.metadata().unwrap().mode() & 0o7777;
        fs::write(&target, b"old").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
        let mut while_written = None;
        let watched = |file: &mut File, bytes: &[u8], kept: Option<&Metadata>| {
            while_written = Some(as_made(file));
            write(file, bytes, kept)
        };
        assert_eq!(replace_by::<()>(&target, b"new", 64, watched), Ok(()));
        assert_eq!((while_written, mode(&target)), (Some(0o600), 0o644));

        // With nothing there, the new file has what any new file in its folder has.
        let new = as_made(&File::create(folder.path().join("made")).unwrap());
        let fresh = folder.path().join("fresh.json");
        let mut while_written = None;
        let watched = |file: &mut File, bytes: &[u8], kept: Option<&Metadata>| {
            while_written = Some(as_made(file));
            write(file, bytes, kept)
        };
        assert_eq!(replace_by::<()>(&fresh, b"new", 64, watched), Ok(()));
        assert_eq!((while_written, mode(&fresh)), (Some(new), new));
    }

    #[test]
    fn a_save_keeps_the_group_and_mode_of_what_it_replaces() {
        let folder = TempDir::new().unwrap();
        let target = folder.path().join("song.json");
        fs::write(&target, b"old").unwrap();
        // The group a new file in this folder is made with, and another this user is in.
        let made = fs::metadata(&target).unwrap().gid();
        let groups = groups();
        let other = groups
            .iter()
            .copied()
            .find(|&group| group != made && chown(&target, None, Some(group)).is_ok());
        if other.is_none() {
            let only = groups.iter().all(|&group| group == made);
            assert!(only, "no group but {made} could be given of {groups:?}");
            eprintln!("this user is in one group, so the group kept is the one made");
        }
        fs::set_permissions(&target, fs::Permissions::from_mode(0o2640)).unwrap();
        let group = fs::metadata(&target).unwrap().gid();
        assert_eq!(group, other.unwrap_or(made));

        assert_eq!(replace::<()>(&target, b"new", 64), Ok(()));
        let saved = fs::metadata(&target).unwrap();
        assert_eq!((saved.gid(), mode(&target)), (group, 0o2640));
        assert_eq!(fs::read(&target).unwrap(), b"new");
    }

    #[test]
    fn a_group_a_file_cannot_be_given_is_given_nothing() {
        let folder = TempDir::new().unwrap();
        let file = File::create(folder.path().join("new")).unwrap();
        let made = file.metadata().unwrap();
        let groups = groups();
        let theirs = (0..)
            .find(|group| *group != made.gid() && !groups.contains(group))
            .unwrap();
        assert_eq!(
            give(&file, 0o2664, made.uid(), theirs).map_err(|error| error.kind()),
            Ok(())
        );
        let given = file.metadata().unwrap();
        let given = (given.gid(), given.mode() & 0o7777);
        if made.uid() == 0 {
            // Whoever runs as root may give a file any group.
            assert_eq!(given, (theirs, 0o2664));
        } else {
            assert_eq!(given, (made.gid(), 0o0604));
        }
    }

    #[test]
    fn a_file_that_was_another_users_does_not_run_as_whoever_saves_it() {
        let folder = TempDir::new().unwrap();
        let file = File::create(folder.path().join("new")).unwrap();
        let made = file.metadata().unwrap();
        let as_given = |file: &File| file.metadata().unwrap().mode() & 0o7777;
        give(&file, 0o4755, made.uid(), made.gid()).unwrap();
        assert_eq!(as_given(&file), 0o4755);
        // Any user but the one who saves.
        let theirs = made.uid().wrapping_add(1);
        give(&file, 0o4755, theirs, made.gid()).unwrap();
        assert_eq!(as_given(&file), 0o0755);
    }
}
