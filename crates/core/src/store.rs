//! Atomic file writes and bounded file reads.
//!
//! All project, preset and take persistence goes through one buffered atomic
//! write (size-checked before touching disk, temp file, fsync of file and
//! parent directory, rename) and one bounded reader.
use anyhow::{bail, ensure, Context, Result};
use std::{
    borrow::Cow,
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static ATOMIC_COUNTER: AtomicU64 = AtomicU64::new(0);
static TAKE_COUNTER: AtomicU64 = AtomicU64::new(0);
pub const MAX_PROJECT_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_RECOVERY_BYTES: u64 = MAX_PROJECT_BYTES;
pub const DEFAULT_UNKEPT_TAKES: usize = 20;

/// Read a file up to `max_bytes`, failing before allocating unbounded memory.
pub fn read_bounded(path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
    let file = File::open(path).with_context(|| format!("Opening {}", path.display()))?;
    let meta_len = file
        .metadata()
        .with_context(|| format!("Reading metadata for {}", path.display()))?
        .len();
    ensure!(
        meta_len <= max_bytes,
        "{} exceeds {max_bytes} byte limit",
        path.display()
    );
    let mut bytes = Vec::with_capacity(meta_len.min(1024 * 1024) as usize);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .with_context(|| format!("Reading {}", path.display()))?;
    ensure!(
        bytes.len() as u64 <= max_bytes,
        "{} exceeds {max_bytes} byte limit",
        path.display()
    );
    Ok(bytes)
}

/// Metadata for one directory entry returned by [`read_dir_entries`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntryInfo {
    pub path: PathBuf,
    pub file_name: String,
    pub is_dir: bool,
    pub is_file: bool,
}

/// Metadata returned by a bounded file preview without loading the document.
#[derive(Clone, Debug, PartialEq)]
pub enum FileMetadataSummary {
    UnsupportedProject {
        reason: String,
    },
    Project {
        title: String,
        bars: usize,
        bpm: f64,
        racks: usize,
        nodes: usize,
    },
    MidiProfile {
        name: String,
        mappings: usize,
    },
    FilterGrooveBank {
        grooves: usize,
    },
    RackPreset {
        name: String,
        category: Option<String>,
        zones: usize,
    },
    TooLarge {
        bytes: u64,
    },
    Unparseable,
    Unknown,
}

/// Where a portable project keeps its song and its samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleFolder {
    pub project: PathBuf,
    pub samples: PathBuf,
}

impl BundleFolder {
    pub fn at(folder: &Path) -> Self {
        Self {
            project: folder.join("project.json"),
            samples: folder.join("samples"),
        }
    }
}

/// Summary returned after exporting a portable Cadence project bundle directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleReport {
    pub project_path: PathBuf,
    pub samples_dir: PathBuf,
    pub samples_copied: usize,
    pub missing_samples: Vec<String>,
}

pub fn current_dir() -> Result<PathBuf> {
    std::env::current_dir().context("Reading current working directory")
}

/// Resolve the user's home directory from `HOME` (or `USERPROFILE` on Windows).
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Expand a leading `~` or `~/` using `HOME` (or `USERPROFILE`), leaving other paths unchanged.
pub fn expand_tilde(raw: &str) -> PathBuf {
    expand_home(raw, home_dir().as_deref())
}

/// The path that `raw` names, where a leading `~` or `~/` means `home`.
pub fn expand_home(raw: &str, home: Option<&Path>) -> PathBuf {
    let trimmed = raw.trim();
    let below_home = match trimmed {
        "~" => Some(""),
        _ => trimmed
            .strip_prefix("~/")
            .or_else(|| trimmed.strip_prefix("~\\")),
    };
    match (home, below_home) {
        (Some(home), Some("")) => home.to_owned(),
        (Some(home), Some(rest)) => home.join(rest),
        _ => PathBuf::from(trimmed),
    }
}

pub fn path_exists(path: &Path) -> bool {
    path.exists()
}

pub fn is_dir(path: &Path) -> bool {
    path.is_dir()
}

pub fn is_file(path: &Path) -> bool {
    path.is_file()
}

pub fn file_len(path: &Path) -> Result<u64> {
    Ok(fs::metadata(path)
        .with_context(|| format!("Reading metadata for {}", path.display()))?
        .len())
}

pub fn canonicalize(path: &Path) -> Result<PathBuf> {
    fs::canonicalize(path).with_context(|| format!("Canonicalizing {}", path.display()))
}

pub fn create_dir_all(path: &Path) -> Result<()> {
    fs::create_dir_all(path).with_context(|| format!("Creating {}", path.display()))
}

pub fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("Removing {}", path.display())),
    }
}

pub fn read_dir_entries(path: &Path) -> Result<Vec<DirEntryInfo>> {
    let read =
        fs::read_dir(path).with_context(|| format!("Reading directory {}", path.display()))?;
    let mut entries = Vec::new();
    const MAX_DIR_SCAN_ENTRIES: usize = 4_096;
    for entry in read.take(MAX_DIR_SCAN_ENTRIES).flatten() {
        let p = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        entries.push(DirEntryInfo {
            is_dir: p.is_dir(),
            is_file: p.is_file(),
            path: p,
            file_name,
        });
    }
    Ok(entries)
}

/// Shared symlink-cycle-safe, item-bounded recursive directory walker used by
/// [`crate::presets::PresetCatalog`] and [`crate::sampler::SampleLibrary`].
///
/// Tracks canonicalized visited directories across roots so cyclic symlinks or
/// overlapping search roots are never re-entered, caps total directory entries
/// inspected across all roots to `max_items`, and yields each regular/symlinked
/// file along with its resolved canonical path without redundant per-file `canonicalize`
/// syscalls for regular files.
pub struct BoundedFileWalker {
    visited_dirs: std::collections::HashSet<PathBuf>,
    scanned_items: usize,
    max_items: usize,
    pub hit_item_limit: bool,
    /// Folders that are there but could not be opened, and why.
    pub unreadable: Vec<(PathBuf, std::io::Error)>,
}

impl BoundedFileWalker {
    pub fn new(max_items: usize) -> Self {
        Self {
            visited_dirs: std::collections::HashSet::new(),
            scanned_items: 0,
            max_items,
            hit_item_limit: false,
            unreadable: Vec::new(),
        }
    }

    /// Walk `root` in deterministic lexicographic order, calling `on_file(path, canonical_path)`.
    /// Returning `std::ops::ControlFlow::Break(())` stops traversal immediately.
    pub fn walk_root(
        &mut self,
        root: &Path,
        mut on_file: impl FnMut(PathBuf, PathBuf) -> std::ops::ControlFlow<()>,
    ) -> std::ops::ControlFlow<()> {
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let real_dir = match dir.canonicalize() {
                Ok(real_dir) => real_dir,
                Err(err) => {
                    self.could_not_open(dir, err);
                    continue;
                }
            };
            if !self.visited_dirs.insert(real_dir.clone()) {
                continue;
            }
            let read_dir = match fs::read_dir(&dir) {
                Ok(read_dir) => read_dir,
                Err(err) => {
                    self.could_not_open(dir, err);
                    continue;
                }
            };
            let remaining = self.max_items.saturating_sub(self.scanned_items);
            let mut children: Vec<PathBuf> = read_dir
                .flatten()
                .take(remaining.saturating_add(1))
                .map(|entry| entry.path())
                .collect();
            let hit_limit_here = children.len() > remaining;
            if hit_limit_here {
                children.truncate(remaining);
                self.hit_item_limit = true;
            }
            self.scanned_items = self.scanned_items.saturating_add(children.len());
            children.sort();
            for child in children {
                let meta = match fs::symlink_metadata(&child) {
                    Ok(meta) => meta,
                    // The folder lists its names but lets nothing in it be opened.
                    Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                        self.could_not_open(dir, err);
                        break;
                    }
                    Err(_) => continue,
                };
                if meta.file_type().is_dir() {
                    stack.push(child);
                } else if child.is_file() {
                    let canonical_child = if meta.file_type().is_symlink() {
                        child.canonicalize().unwrap_or_else(|_| child.clone())
                    } else if let Some(fname) = child.file_name() {
                        real_dir.join(fname)
                    } else {
                        child.clone()
                    };
                    if on_file(child, canonical_child).is_break() {
                        return std::ops::ControlFlow::Break(());
                    }
                }
            }
            if hit_limit_here || self.scanned_items >= self.max_items {
                self.hit_item_limit = true;
                return std::ops::ControlFlow::Break(());
            }
        }
        std::ops::ControlFlow::Continue(())
    }

    fn could_not_open(&mut self, dir: PathBuf, err: std::io::Error) {
        if err.kind() != std::io::ErrorKind::NotFound {
            self.unreadable.push((dir, err));
        }
    }
}

/// The file that a link at `path` points to, or `path` itself. A linked file's neighbors, such as
/// a song's samples, are beside the file it points to.
pub fn follow_link(path: &Path) -> Result<Cow<'_, Path>> {
    if !path.is_symlink() {
        return Ok(path.into());
    }
    let file = path.canonicalize();
    Ok(file
        .with_context(|| format!("Finding what {} links to", path.display()))?
        .into())
}

/// The folder of the files that belong with `path`, such as a song's samples. For a linked file,
/// that is where the file it points to is.
pub fn folder_of(path: &Path) -> PathBuf {
    let file = follow_link(path);
    let folder = file.as_deref().unwrap_or(path).parent();
    let named = folder.filter(|folder| !folder.as_os_str().is_empty());
    named.unwrap_or_else(|| Path::new(".")).to_path_buf()
}

/// Where a save goes, and what becomes of a file that is already there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    path: PathBuf,
    replace: bool,
}

impl Destination {
    /// A name that is free. If a file turns up there first, the save fails and leaves it alone.
    pub fn unused(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            replace: false,
        }
    }

    /// The file being updated, or one that the musician agreed to replace.
    pub fn replacing(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            replace: true,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn replaces(&self) -> bool {
        self.replace
    }

    /// Another file of the same save, under the same terms.
    pub fn with_path(&self, path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            replace: self.replace,
        }
    }

    /// Write `payload` here in one step, refused over `max_bytes`. A linked file stays linked, and
    /// what it links to is written.
    pub fn write(&self, max_bytes: u64, payload: &[u8]) -> Result<()> {
        self.publish(StagedFile::holding(&self.path, max_bytes, payload)?)
    }

    /// Write here in one step what `fill` puts in the file, such as audio while it renders. If it
    /// fails, nothing is left behind.
    pub fn write_with<T>(&self, fill: impl FnOnce(&mut File) -> Result<T>) -> Result<T> {
        let (staged, value) = StagedFile::filled(&follow_link(&self.path)?, fill)?;
        self.publish(staged)?;
        Ok(value)
    }

    /// Put a finished file in place under the terms of this save.
    pub fn publish(&self, staged: StagedFile) -> Result<()> {
        match self.replace {
            true => staged.publish(),
            false => staged.publish_unused(),
        }
    }
}

/// A finished file that waits beside `path` to take its place. Until it is published, `path` stays
/// as it was, and dropping this instead leaves nothing behind.
#[must_use = "publish the file to put it in place"]
pub struct StagedFile {
    temp: PathBuf,
    path: PathBuf,
}

impl StagedFile {
    /// `payload`, refused over `max_bytes`. A linked file stays linked, and what it links to is
    /// replaced.
    pub fn holding(path: &Path, max_bytes: u64, payload: &[u8]) -> Result<Self> {
        ensure!(
            payload.len() as u64 <= max_bytes,
            "Refusing to write {} ({} bytes exceeds {max_bytes} byte limit)",
            path.display(),
            payload.len()
        );
        let (staged, ()) = Self::filled(&follow_link(path)?, |file| {
            let mut buffered = BufWriter::new(file);
            buffered.write_all(payload)?;
            Ok(buffered.flush()?)
        })?;
        Ok(staged)
    }

    /// A copy of the file `from`. A link at `path` gives way to a file of its own, and what it
    /// links to is left alone.
    pub fn copy_of(from: &Path, path: &Path) -> Result<Self> {
        let mut source = File::open(from).with_context(|| format!("Reading {}", from.display()))?;
        let (staged, _) = Self::filled(path, |file| Ok(io::copy(&mut source, file)?))?;
        Ok(staged)
    }

    fn filled<T>(path: &Path, fill: impl FnOnce(&mut File) -> Result<T>) -> Result<(Self, T)> {
        ensure!(path.file_name().is_some(), "Destination needs a filename");
        let parent = Self::parent(path);
        if !parent.exists() {
            fs::create_dir_all(parent).with_context(|| format!("Creating {}", parent.display()))?;
        }
        let (mut file, temp) = Self::temporary(parent)
            .with_context(|| format!("Creating temporary file for {}", path.display()))?;
        let staged = Self {
            temp,
            path: path.to_path_buf(),
        };
        let written = fill(&mut file).and_then(|value| {
            file.sync_all()?;
            Ok(value)
        });
        // Windows removes only a closed file.
        drop(file);
        let value = written.with_context(|| format!("Writing {}", path.display()))?;
        Ok((staged, value))
    }

    fn temporary(folder: &Path) -> io::Result<(File, PathBuf)> {
        loop {
            // The name stands alone, since adding to a long one could make it too long for the disk.
            let temp = folder.join(format!(
                ".cadence.{}.{}.tmp",
                std::process::id(),
                ATOMIC_COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            match OpenOptions::new().write(true).create_new(true).open(&temp) {
                Ok(file) => return Ok((file, temp)),
                // An earlier program with this number may have been cut off before it cleaned up.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }

    fn parent(path: &Path) -> &Path {
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
        parent.unwrap_or_else(|| Path::new("."))
    }

    /// Put the file in place only if nothing has its name yet.
    pub fn publish_unused(self) -> Result<()> {
        // Creating the file claims the name on every kind of disk, which a hard link would not.
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.path)
            .map_err(|error| match error.kind() {
                io::ErrorKind::AlreadyExists => {
                    anyhow::anyhow!("{} already exists", self.path.display())
                }
                _ => anyhow::Error::new(error).context(format!("Writing {}", self.path.display())),
            })?;
        let path = self.path.clone();
        self.publish().inspect_err(|_| {
            let _ = fs::remove_file(&path);
        })
    }

    /// Put the file in place in one step.
    pub fn publish(self) -> Result<()> {
        fs::rename(&self.temp, &self.path)
            .with_context(|| format!("Writing {}", self.path.display()))?;
        sync_directory(Self::parent(&self.path));
        Ok(())
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        // Once published, there is nothing here to remove.
        let _ = fs::remove_file(&self.temp);
    }
}

/// Write raw `payload` bytes atomically through a sibling temp file, refusing
/// writes over `max_bytes` before touching disk. A linked file stays linked, and
/// what it links to is written.
pub fn write_atomic_bytes(path: &Path, max_bytes: u64, payload: &[u8]) -> Result<()> {
    StagedFile::holding(path, max_bytes, payload)?.publish()
}

/// Write `path` atomically through a sibling temp file, refusing writes over
/// `max_bytes` before touching disk. Syncs both the file and its parent directory.
pub fn write_atomic(
    path: &Path,
    max_bytes: u64,
    write_fn: impl FnOnce(&mut Vec<u8>) -> Result<()>,
) -> Result<()> {
    let mut payload = Vec::new();
    write_fn(&mut payload)?;
    write_atomic_bytes(path, max_bytes, &payload)
}

#[cfg(unix)]
fn sync_directory(dir: &Path) {
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_directory(_dir: &Path) {}

/// Per-project session state directory holding an exclusive instance lock,
/// crash-recovery snapshots, and auto-recorded session takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionDir {
    root: PathBuf,
}

/// Exclusive process lock guarding a [`SessionDir`]. Backed by an OS advisory lock
/// (`flock` / `LockFileEx`) so crashed holders release atomically without TOCTOU unlink races.
#[derive(Debug)]
pub struct InstanceLock {
    session: SessionDir,
    file: File,
}

impl InstanceLock {
    /// The directory this lock guards.
    pub fn session(&self) -> &SessionDir {
        &self.session
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        let path = self.session.lock_path();
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let same_file = self
                .file
                .metadata()
                .ok()
                .zip(fs::metadata(&path).ok())
                .is_some_and(|(fd_meta, path_meta)| {
                    fd_meta.dev() == path_meta.dev() && fd_meta.ino() == path_meta.ino()
                });
            if same_file {
                let _ = fs::remove_file(&path);
            }
        }
        let _ = self.file.unlock();
        #[cfg(not(unix))]
        {
            let _ = fs::remove_file(&path);
        }
    }
}

impl SessionDir {
    /// Use an explicit session directory (primarily for tests and `--session-dir`).
    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }

    /// Resolve the platform state directory for a project file path.
    pub fn for_project(project_path: &Path) -> Result<Self> {
        let canonical = project_path
            .canonicalize()
            .or_else(|_| {
                let abs = if project_path.is_absolute() {
                    project_path.to_path_buf()
                } else {
                    std::env::current_dir()?.join(project_path)
                };
                Ok::<PathBuf, std::io::Error>(abs)
            })
            .with_context(|| format!("Resolving session key for {}", project_path.display()))?;
        let stem: String = canonical
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("project")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .take(32)
            .collect();
        let hash = fnv1a_64(canonical.to_string_lossy().as_bytes());
        let base = platform_state_dir()?;
        Ok(Self {
            root: base.join("sessions").join(format!("{stem}-{hash:016x}")),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn lock_path(&self) -> PathBuf {
        self.root.join("lock")
    }

    pub fn takes_dir(&self) -> PathBuf {
        self.root.join("takes")
    }

    /// Safe maximum byte length for a Unix domain socket path (`sun_path` is 104 bytes on macOS).
    #[cfg(unix)]
    pub const MAX_UNIX_SOCKET_PATH_BYTES: usize = 96;

    pub fn ctl_socket_path(&self) -> PathBuf {
        let direct = self.root.join("ctl.sock");
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            if direct.as_os_str().as_bytes().len() > Self::MAX_UNIX_SOCKET_PATH_BYTES {
                let hash = fnv1a_64(self.root.as_os_str().as_bytes());
                let name = format!("cadence-ctl-{hash:016x}.sock");
                let candidate = std::env::temp_dir().join(&name);
                if candidate.as_os_str().as_bytes().len() <= Self::MAX_UNIX_SOCKET_PATH_BYTES {
                    return candidate;
                }
                return PathBuf::from("/tmp").join(name);
            }
        }
        direct
    }

    pub fn ear_wav_path(&self) -> PathBuf {
        self.root.join("ear.wav")
    }

    pub fn eye_png_path(&self) -> PathBuf {
        self.root.join("eye.png")
    }

    /// Root directory containing all per-project session directories on this host.
    pub fn sessions_dir() -> Result<PathBuf> {
        Ok(platform_state_dir()?.join("sessions"))
    }

    /// Acquire the exclusive session lock via OS advisory locking, overwriting any
    /// unlocked stale PID file left behind by a crashed process without TOCTOU unlink races.
    pub fn acquire_lock(&self) -> Result<InstanceLock> {
        use std::io::{Seek, SeekFrom};

        fs::create_dir_all(&self.root)
            .with_context(|| format!("Creating session directory {}", self.root.display()))?;
        let lock_path = self.lock_path();
        let pid = std::process::id();
        for _ in 0..8 {
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&lock_path)
                .with_context(|| format!("Opening session lock {}", lock_path.display()))?;
            match file.try_lock() {
                Ok(()) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::MetadataExt;
                        let fd_meta = file.metadata()?;
                        let Ok(path_meta) = fs::metadata(&lock_path) else {
                            continue;
                        };
                        if fd_meta.dev() != path_meta.dev() || fd_meta.ino() != path_meta.ino() {
                            continue;
                        }
                    }
                    file.set_len(0)?;
                    file.seek(SeekFrom::Start(0))?;
                    writeln!(file, "{pid}")?;
                    file.sync_all()?;
                    sync_directory(&self.root);
                    return Ok(InstanceLock {
                        session: self.clone(),
                        file,
                    });
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    let holder = read_lock_pid(&lock_path);
                    if let Some(holder_pid) = holder {
                        bail!(
                            "Another Cadence instance (pid {holder_pid}) holds the session lock at {}",
                            lock_path.display()
                        );
                    }
                    bail!(
                        "Another Cadence instance holds the session lock at {}",
                        lock_path.display()
                    );
                }
                Err(std::fs::TryLockError::Error(err)) => {
                    return Err(err)
                        .with_context(|| format!("Locking session lock {}", lock_path.display()));
                }
            }
        }
        bail!("Could not acquire session lock at {}", lock_path.display())
    }

    /// Every recovery snapshot in this session, oldest first.
    pub fn recovery_paths(&self) -> Result<Vec<PathBuf>> {
        let numbered = self.numbered_recoveries()?;
        Ok(numbered.into_iter().map(|(_, path)| path).collect())
    }

    /// An unused snapshot path that orders after every snapshot already here:
    /// `recovery.json`, then `recovery-2.json`, `recovery-3.json` and so on.
    pub fn next_recovery_path(&self) -> Result<PathBuf> {
        let number = match self.numbered_recoveries()?.last() {
            None => return Ok(self.root.join("recovery.json")),
            Some((latest, _)) => latest
                .checked_add(1)
                .context("Recovery snapshot numbers exhausted")?,
        };
        Ok(self.root.join(format!("recovery-{number}.json")))
    }

    fn numbered_recoveries(&self) -> Result<Vec<(u32, PathBuf)>> {
        let reading = || format!("Reading session directory {}", self.root.display());
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err).with_context(reading),
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.with_context(reading)?;
            if let Some(number) = recovery_number(&entry.file_name().to_string_lossy()) {
                found.push((number, entry.path()));
            }
        }
        found.sort();
        Ok(found)
    }

    /// Allocate a unique path for a new auto-recorded session take.
    pub fn next_take_path(&self) -> Result<PathBuf> {
        next_session_take_path(&self.takes_dir())
    }
}

/// `mix.wav` as `mix-2.wav`, for keeping a file beside one that has its name. What kind of file it
/// is stays at the end, as in `bass-2.preset.json`.
pub fn numbered(file: &Path, number: usize) -> PathBuf {
    const KINDS: [&str; 4] = [".preset.json", ".midi.json", ".take.jsonl", ".cadence.json"];
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let lower = name.to_ascii_lowercase();
    let kind = KINDS.into_iter().find(|kind| lower.ends_with(kind));
    let kind = kind.map_or_else(
        || Path::new(&*name).extension().map_or(0, |ext| ext.len() + 1),
        str::len,
    );
    let (stem, kind) = name.split_at(name.len() - kind);
    file.with_file_name(format!("{stem}-{number}{kind}"))
}

/// Allocate a unique `.take.jsonl` path inside `takes_dir`, creating the directory if needed.
pub fn next_session_take_path(takes_dir: &Path) -> Result<PathBuf> {
    fs::create_dir_all(takes_dir)
        .with_context(|| format!("Creating takes directory {}", takes_dir.display()))?;
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let pid = std::process::id();
    let seq = TAKE_COUNTER.fetch_add(1, Ordering::Relaxed);
    Ok(takes_dir.join(session_take_name(ms, pid, seq)))
}

/// The name a session gives a recording of its own.
pub fn session_take_name(ms: u128, pid: u32, seq: u64) -> String {
    format!("take-{ms:016}-{pid}-{seq:04}.take.jsonl")
}

/// Whether a session named this file, which makes it the session's to clear.
pub fn is_session_take(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    let numbers = name
        .and_then(|name| name.strip_prefix("take-")?.strip_suffix(".take.jsonl"))
        .map(|numbers| numbers.split('-').collect::<Vec<_>>());
    let digits = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    numbers.is_some_and(|n| n.len() == 3 && n[0].len() >= 16 && n.iter().all(digits))
}

/// Keep `latest` and the newest of the session's other recordings, `max_keep` in all, and delete
/// the rest in its folder. Nothing is newer than `latest`, so a file dated after it was made while
/// the clock was wrong and goes first. Anything the session didn't name, such as a take the
/// musician saved, stays. An error comes only after everything that can be deleted has been.
pub fn clear_old_takes(latest: &Path, max_keep: usize) -> Result<usize> {
    const MAX_PRUNE_SCAN_ENTRIES: usize = 4_096;
    let takes_dir = latest.parent().context("A recording needs a folder")?;
    let sealed = fs::metadata(latest).and_then(|m| m.modified()).ok();
    let mut files: Vec<(bool, SystemTime, String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(takes_dir)
        .with_context(|| format!("Reading takes directory {}", takes_dir.display()))?
        .take(MAX_PRUNE_SCAN_ENTRIES)
    {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path != latest && path.is_file() && is_session_take(&path) {
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);
            let possible = sealed.is_none_or(|sealed| modified <= sealed);
            files.push((possible, modified, name, path));
        }
    }
    // Newest first. The name breaks a tie, since it starts with the time.
    files.sort_by(|a, b| b.cmp(a));
    let (mut removed, mut left) = (0, Vec::new());
    for (.., old) in files.into_iter().skip(max_keep.saturating_sub(1)) {
        match remove_file(&old) {
            Ok(()) => removed += 1,
            Err(error) => left.push((old, error)),
        }
    }
    let Some((path, error)) = left.first() else {
        return Ok(removed);
    };
    anyhow::bail!(
        "Could not clear {} old recording{}: {} at {}",
        left.len(),
        if left.len() == 1 { "" } else { "s" },
        error.root_cause(),
        path.display()
    )
}

fn platform_state_dir() -> Result<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_STATE_HOME") {
        if !xdg.trim().is_empty() {
            return Ok(PathBuf::from(xdg).join("cadence"));
        }
    }
    #[cfg(target_os = "macos")]
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return Ok(PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("cadence"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return Ok(PathBuf::from(home)
                .join(".local")
                .join("state")
                .join("cadence"));
        }
    }
    Ok(std::env::temp_dir().join("cadence"))
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn recovery_number(file_name: &str) -> Option<u32> {
    let suffix = file_name.strip_prefix("recovery")?.strip_suffix(".json")?;
    if suffix.is_empty() {
        return Some(1);
    }
    suffix.strip_prefix('-')?.parse().ok()
}

fn read_lock_pid(path: &Path) -> Option<u32> {
    let bytes = read_bounded(path, 64).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    text.trim().parse::<u32>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_claimed_for_a_file_that_never_arrives_is_given_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mix.wav");
        let staged = StagedFile::holding(&path, 8, b"mix").unwrap();
        fs::remove_file(&staged.temp).unwrap();
        assert!(staged.publish_unused().is_err());
        assert!(!path.exists());
    }

    #[test]
    fn temporary_files_an_interrupted_program_left_are_neither_used_nor_removed() {
        let dir = tempfile::tempdir().unwrap();
        let next = ATOMIC_COUNTER.load(Ordering::Relaxed);
        let left = |n| format!(".cadence.{}.{n}.tmp", std::process::id());
        let left: Vec<_> = (next..next + 200)
            .map(|n| dir.path().join(left(n)))
            .collect();
        for path in &left {
            fs::write(path, b"half a mix").unwrap();
        }
        let path = dir.path().join("mix.wav");
        write_atomic_bytes(&path, 8, b"mix").unwrap();
        assert_eq!(fs::read(path).unwrap(), b"mix");
        assert!(left.iter().all(|p| fs::read(p).unwrap() == b"half a mix"));
    }

    #[test]
    fn a_numbered_name_keeps_what_kind_of_file_it_is() {
        for (name, second) in [
            ("songs/mix.wav", "songs/mix-2.wav"),
            ("bass.preset.json", "bass-2.preset.json"),
            ("jam.take.jsonl", "jam-2.take.jsonl"),
            ("BASS.PRESET.JSON", "BASS-2.PRESET.JSON"),
            ("live.v2.json", "live.v2-2.json"),
            ("README", "README-2"),
        ] {
            assert_eq!(numbered(Path::new(name), 2), Path::new(second));
        }
    }

    #[test]
    fn a_save_replaces_a_file_only_when_told_to() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deep").join("kick.json");
        Destination::unused(&path).write(64, b"first").unwrap();
        let refused = Destination::unused(&path).write(64, b"second");
        assert!(refused.unwrap_err().to_string().contains("already exists"));
        assert_eq!(fs::read(&path).unwrap(), b"first");
        Destination::replacing(&path).write(64, b"third").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"third");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn write_atomic_enforces_size_limit_and_preserves_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.json");
        write_atomic(&path, 64, |buf| {
            buf.extend_from_slice(b"{\"ok\":true}\n");
            Ok(())
        })
        .unwrap();
        assert_eq!(read_bounded(&path, 64).unwrap(), b"{\"ok\":true}\n");
        assert!(read_bounded(&path, 4).is_err());

        // Oversized write fails before modifying the existing file.
        let err = write_atomic(&path, 8, |buf| {
            buf.extend_from_slice(b"0123456789abcdef");
            Ok(())
        });
        assert!(err.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{\"ok\":true}\n");
    }

    #[cfg(unix)]
    #[test]
    fn writing_a_linked_file_updates_what_it_links_to() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let kept = dir.path().join("kept");
        fs::create_dir(&kept).unwrap();
        fs::write(kept.join("song.json"), b"old").unwrap();
        let link = dir.path().join("song.json");
        symlink("kept/song.json", &link).unwrap();
        write_atomic_bytes(&link, 64, b"new").unwrap();
        assert_eq!(fs::read(kept.join("song.json")).unwrap(), b"new");
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("kept/song.json"));

        // The drive or folder it points to may only be away for now.
        fs::remove_dir_all(&kept).unwrap();
        assert!(write_atomic_bytes(&link, 64, b"newer").is_err());
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("kept/song.json"));
    }

    #[test]
    fn instance_lock_blocks_live_holder_and_clears_stale_pid() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionDir::at(dir.path().join("session"));
        let lock = session.acquire_lock().unwrap();
        assert!(session.lock_path().is_file());
        // Second acquisition while live process holds it must fail.
        assert!(session.acquire_lock().is_err());
        drop(lock);
        assert!(!session.lock_path().exists());

        // Simulate a crash leaving a stale dead PID in the lock file.
        fs::write(session.lock_path(), "99999999\n").unwrap();
        let lock2 = session.acquire_lock().unwrap();
        assert_eq!(
            read_lock_pid(&session.lock_path()),
            Some(std::process::id())
        );
        drop(lock2);
    }

    #[test]
    fn recovery_paths_never_reuse_a_snapshot_and_order_numerically() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionDir::at(dir.path().join("session"));
        assert!(session.recovery_paths().unwrap().is_empty());

        let mut written = Vec::new();
        for _ in 1..=11 {
            let path = session.next_recovery_path().unwrap();
            assert!(!path.exists());
            write_atomic(&path, MAX_RECOVERY_BYTES, |buf| {
                buf.extend_from_slice(b"{}\n");
                Ok(())
            })
            .unwrap();
            written.push(path);
            assert_eq!(session.recovery_paths().unwrap(), written);
        }

        // Removing an older snapshot leaves the order of the others intact.
        fs::remove_file(session.root().join("recovery.json")).unwrap();
        fs::write(session.root().join("recovery-notes.json"), "{}").unwrap();
        assert_eq!(
            session.next_recovery_path().unwrap(),
            session.root().join("recovery-12.json")
        );
    }

    #[test]
    fn pruning_keeps_the_newest_takes() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionDir::at(dir.path().join("session"));

        // Create 25 takes and prune down to 20.
        let mut paths = Vec::new();
        for _ in 0..25 {
            let p = session.next_take_path().unwrap();
            fs::write(&p, b"{}\n").unwrap();
            paths.push(p);
        }
        let latest = paths.last().unwrap();
        assert_eq!(clear_old_takes(latest, 20).unwrap(), 5);
        assert!(paths[..5].iter().all(|path| !path.exists()));
        assert!(paths[5..].iter().all(|path| path.is_file()));
    }

    #[test]
    fn a_clock_that_ran_ahead_never_costs_a_recording_made_since() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionDir::at(dir.path().to_owned());
        let now = SystemTime::now();
        let record = |ahead| {
            let path = session.next_take_path().unwrap();
            let file = fs::File::create_new(&path).unwrap();
            let ahead = std::time::Duration::from_secs(ahead);
            file.set_modified(now + ahead).unwrap();
            path
        };
        let wrong = [3_600, 3_601, 3_602].map(record);
        let since = [1, 2, 3].map(|second| {
            let path = record(second);
            clear_old_takes(&path, 3).unwrap();
            path
        });
        assert!(since.iter().all(|path| path.exists()));
        assert!(wrong.iter().all(|path| !path.exists()));
    }

    #[test]
    fn clearing_old_recordings_never_takes_one_the_musician_saved_beside_them() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionDir::at(dir.path().to_owned());
        let older = session.next_take_path().unwrap();
        let latest = session.next_take_path().unwrap();
        let saved = [
            "night-drive-001",
            "take-001",
            "take-2026-12-29",
            "take-20261229193000-1-1",
            "take-0001767052800000",
            "take-0001767052800000-81-0002-2",
            "take-0001767052800000-81-0002-chorus",
        ]
        .map(|name| session.takes_dir().join(format!("{name}.take.jsonl")));
        for path in saved.iter().chain([&older, &latest]) {
            fs::write(path, b"{}\n").unwrap();
        }
        assert_eq!(clear_old_takes(&latest, 1).unwrap(), 1);
        assert!(!older.exists());
        assert!(latest.exists() && saved.iter().all(|path| path.exists()));
    }

    #[cfg(unix)]
    #[test]
    fn ctl_socket_path_falls_back_under_sun_len_deterministically() {
        use std::os::unix::ffi::OsStrExt;
        let short = SessionDir::at(PathBuf::from("/tmp/cadence-short"));
        assert_eq!(
            short.ctl_socket_path(),
            PathBuf::from("/tmp/cadence-short/ctl.sock")
        );

        let long_root = PathBuf::from(format!("/tmp/{}/session", "very-long-segment-".repeat(8)));
        let long = SessionDir::at(long_root.clone());
        let sock = long.ctl_socket_path();
        assert!(
            sock.as_os_str().as_bytes().len() <= SessionDir::MAX_UNIX_SOCKET_PATH_BYTES,
            "fallback socket path must stay within Unix SUN_LEN: {}",
            sock.display()
        );
        assert_eq!(
            sock,
            SessionDir::at(long_root).ctl_socket_path(),
            "fallback socket path must be deterministic across server and client"
        );
    }

    #[test]
    fn expand_tilde_resolves_home_prefix_and_preserves_other_paths() {
        assert_eq!(
            expand_tilde("relative/samples"),
            PathBuf::from("relative/samples")
        );
        assert_eq!(
            expand_tilde("  /abs/presets  "),
            PathBuf::from("/abs/presets")
        );
        if let Some(home) = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
        {
            assert_eq!(expand_tilde("~"), home);
            assert_eq!(expand_tilde("~/Samples/Drums"), home.join("Samples/Drums"));
        }
    }

    #[test]
    fn instance_lock_is_exclusive_while_held_and_releases_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionDir::at(dir.path().to_path_buf());
        let lock = session.acquire_lock().unwrap();
        assert!(session.acquire_lock().is_err());
        drop(lock);
        let reacquired = session.acquire_lock().unwrap();
        drop(reacquired);
    }
}
