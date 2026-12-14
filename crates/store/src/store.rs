//! Atomic file writes and bounded file reads.
//!
//! All project, preset and take persistence goes through one buffered atomic
//! write (size-checked before touching disk, temp file, fsync of file and
//! parent directory, rename) and one bounded reader.
use anyhow::{bail, ensure, Context, Result};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufWriter, Read, Write},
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
    let trimmed = raw.trim();
    if trimmed == "~" {
        if let Some(dir) = home_dir() {
            return dir;
        }
    } else if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        if let Some(dir) = home_dir() {
            return dir.join(rest);
        }
    }
    PathBuf::from(trimmed)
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

pub fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

/// Detect whether the filesystem hosting `path` (or its nearest existing ancestor)
/// folds ASCII filename case (e.g. default APFS / NTFS).
pub fn is_case_insensitive_path(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        for ancestor in path.ancestors() {
            let Some(name) = ancestor.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !name.bytes().any(|b| b.is_ascii_alphabetic()) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(ancestor) else {
                continue;
            };
            let Some(parent) = ancestor.parent() else {
                continue;
            };
            let swapped: String = name
                .chars()
                .map(|c| {
                    if c.is_ascii_lowercase() {
                        c.to_ascii_uppercase()
                    } else if c.is_ascii_uppercase() {
                        c.to_ascii_lowercase()
                    } else {
                        c
                    }
                })
                .collect();
            if swapped == name {
                continue;
            }
            return fs::symlink_metadata(parent.join(swapped))
                .is_ok_and(|alt| alt.dev() == meta.dev() && alt.ino() == meta.ino());
        }
        cfg!(target_os = "macos")
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        cfg!(windows)
    }
}

/// Snapshot identity of an existing regular file, used to guard replacements
/// against concurrent modification or file swapping between review and publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileIdentity {
    pub device: u64,
    pub inode: u64,
    pub len: u64,
    pub modified_nanos: u128,
    pub content_hash: u64,
}

fn metadata_dev_ino(meta: &fs::Metadata) -> (u64, u64) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        (0, 0)
    }
}

fn metadata_modified_nanos(meta: &fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

fn identity_from_open_file(file: &mut File, meta: &fs::Metadata) -> Result<FileIdentity> {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut buf = [0u8; 16 * 1024];
    let mut read_len = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        read_len = read_len.saturating_add(n as u64);
        for &b in &buf[..n] {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    let (device, inode) = metadata_dev_ino(meta);
    Ok(FileIdentity {
        device,
        inode,
        len: read_len,
        modified_nanos: metadata_modified_nanos(meta),
        content_hash: hash,
    })
}

/// Inspect an existing regular file (refusing symlinks and directories) and return its
/// [`FileIdentity`] token for [`WriteMode::ReplaceMatching`].
pub fn file_identity(path: &Path) -> Result<FileIdentity> {
    let lstat =
        fs::symlink_metadata(path).with_context(|| format!("Inspecting {}", path.display()))?;
    ensure!(
        !lstat.file_type().is_symlink(),
        "Refusing to address symlink {}",
        path.display()
    );
    ensure!(
        lstat.file_type().is_file(),
        "Expected regular file: {}",
        path.display()
    );
    let mut file = File::open(path).with_context(|| format!("Opening {}", path.display()))?;
    let fstat = file
        .metadata()
        .with_context(|| format!("Reading metadata for {}", path.display()))?;
    ensure!(
        metadata_dev_ino(&lstat) == metadata_dev_ino(&fstat),
        "File changed while inspecting {}",
        path.display()
    );
    identity_from_open_file(&mut file, &fstat)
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
/// [`cadence_sound::presets::PresetCatalog`] and [`cadence_audio_codec::sampler::SampleLibrary`].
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
}

impl BoundedFileWalker {
    pub fn new(max_items: usize) -> Self {
        Self {
            visited_dirs: std::collections::HashSet::new(),
            scanned_items: 0,
            max_items,
            hit_item_limit: false,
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
            let Ok(real_dir) = dir.canonicalize() else {
                continue;
            };
            if !self.visited_dirs.insert(real_dir.clone()) {
                continue;
            }
            let Ok(read_dir) = fs::read_dir(&dir) else {
                continue;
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
                let Ok(meta) = fs::symlink_metadata(&child) else {
                    continue;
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
}

/// Authority to replace a destination is independent of its presence at selection time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteMode {
    CreateNew,
    Replace,
    /// Replace an existing regular file only if its live storage identity still matches
    /// the snapshot reviewed at authorization time (refusing concurrent modifications or symlinks).
    ReplaceMatching(FileIdentity),
}

fn check_leaf_regular_or_missing(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            ensure!(
                !meta.file_type().is_symlink(),
                "Refusing to overwrite symlink {}",
                path.display()
            );
            ensure!(
                meta.file_type().is_file(),
                "Destination is not a regular file: {}",
                path.display()
            );
            Ok(Some(meta))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("Inspecting {}", path.display())),
    }
}

/// Atomically publish a staged sibling file at `temp` into `path` under `mode`.
/// Returns `true` when `temp` was moved (`rename`), `false` when `temp` was linked (`CreateNew`).
fn publish_staged_path(temp: &Path, path: &Path, mode: WriteMode) -> Result<bool> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let moved = match mode {
        WriteMode::CreateNew => {
            fs::hard_link(temp, path)?;
            false
        }
        WriteMode::Replace => {
            let _ = check_leaf_regular_or_missing(path)?;
            fs::rename(temp, path)?;
            true
        }
        WriteMode::ReplaceMatching(expected) => {
            let Some(lstat) = check_leaf_regular_or_missing(path)? else {
                bail!(
                    "Destination disappeared before replacement: {}",
                    path.display()
                );
            };
            let mut existing =
                File::open(path).with_context(|| format!("Opening {}", path.display()))?;
            #[cfg(unix)]
            existing
                .lock()
                .with_context(|| format!("Locking {}", path.display()))?;
            let verify_and_rename = (|| -> Result<()> {
                let Some(lstat2) = check_leaf_regular_or_missing(path)? else {
                    bail!(
                        "Destination disappeared before replacement: {}",
                        path.display()
                    );
                };
                let fstat = existing.metadata()?;
                ensure!(
                    metadata_dev_ino(&lstat) == metadata_dev_ino(&fstat)
                        && metadata_dev_ino(&lstat2) == metadata_dev_ino(&fstat),
                    "Destination {} was replaced by another writer; preserving competing file",
                    path.display()
                );
                let actual = identity_from_open_file(&mut existing, &fstat)?;
                ensure!(
                    actual == expected,
                    "Destination {} changed since review; preserving competing file",
                    path.display()
                );
                #[cfg(not(unix))]
                drop(existing);
                fs::rename(temp, path)?;
                Ok(())
            })();
            #[cfg(unix)]
            let _ = existing.unlock();
            verify_and_rename?;
            true
        }
    };
    sync_directory(parent);
    Ok(moved)
}

/// Publish a finalized sibling [`tempfile::NamedTempFile`] under `mode`, enforcing
/// symlink-leaf refusal, [`WriteMode::ReplaceMatching`] verification, and parent directory sync.
pub fn publish_named_temp_file(
    file: tempfile::NamedTempFile,
    path: &Path,
    mode: WriteMode,
) -> Result<()> {
    let temp_path = file.into_temp_path();
    match publish_staged_path(&temp_path, path, mode) {
        Ok(true) => {
            let _ = temp_path.keep();
            Ok(())
        }
        Ok(false) => {
            // Publication succeeded even if removing the temporary link fails.
            let _ = temp_path.close();
            Ok(())
        }
        Err(err) => Err(err),
    }
}

/// Atomically replace a file with bounded, fully written bytes.
pub fn write_atomic_bytes(path: &Path, max_bytes: u64, payload: &[u8]) -> Result<()> {
    publish_atomic_bytes(path, max_bytes, payload, WriteMode::Replace)
}

/// Publish through a sibling temporary file. A new destination is claimed
/// atomically at publication, even if another writer raced the file chooser.
pub fn publish_atomic_bytes(
    path: &Path,
    max_bytes: u64,
    payload: &[u8],
    mode: WriteMode,
) -> Result<()> {
    ensure!(
        payload.len() as u64 <= max_bytes,
        "Refusing to write {} ({} bytes exceeds {max_bytes} byte limit)",
        path.display(),
        payload.len()
    );
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !parent.exists() {
        fs::create_dir_all(parent).with_context(|| format!("Creating {}", parent.display()))?;
    }
    let name = path
        .file_name()
        .context("Destination needs a filename")?
        .to_string_lossy();
    let temp = parent.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        ATOMIC_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .with_context(|| format!("Creating temporary file for {}", path.display()))?;
    let result = (|| -> Result<()> {
        {
            let mut buffered = BufWriter::new(&mut file);
            buffered.write_all(payload)?;
            buffered.flush()?;
        }
        file.sync_all()?;
        drop(file);
        let moved = publish_staged_path(&temp, path, mode)?;
        if !moved {
            // Publication has succeeded even if the temporary name cannot be removed.
            let _ = fs::remove_file(&temp);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.with_context(|| format!("Writing {}", path.display()))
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
pub fn sync_directory(dir: &Path) {
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
}

#[cfg(not(unix))]
pub fn sync_directory(_dir: &Path) {}

/// Build a complete export beside its destination on the same volume.
/// A native chooser can supply an existing empty directory. Never merge
/// with its contents or follow a directory link at the destination.
pub fn publish_directory<T>(
    destination: &Path,
    build: impl FnOnce(&Path) -> Result<T>,
) -> Result<T> {
    let name = destination
        .file_name()
        .context("Choose a new or empty folder")?;
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let parent = parent.canonicalize()?;
    let target = parent.join(name);
    match fs::symlink_metadata(&target) {
        Ok(meta) => ensure!(
            meta.is_dir() && fs::read_dir(&target)?.next().is_none(),
            "Choose a new or empty folder: {}",
            target.display()
        ),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    let stage = tempfile::Builder::new()
        .prefix(".cadence-")
        .tempdir_in(&parent)?;
    let result = build(stage.path())?;
    sync_directory(stage.path());
    // Directory rename cannot replace a file, symlink or nonempty directory,
    // including one created by another writer while the export was running.
    fs::rename(stage.path(), &target)
        .with_context(|| format!("Publishing folder at {}", target.display()))?;
    let _ = stage.keep();
    sync_directory(&parent);
    Ok(result)
}

/// Per-project session state directory holding an exclusive instance lock,
/// crash-recovery autosave (`recovery.json`), and auto-recorded session takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionDir {
    root: PathBuf,
}

/// Exclusive process lock guarding a [`SessionDir`]. Backed by an OS advisory lock
/// (`flock` / `LockFileEx`) so crashed holders release atomically without TOCTOU unlink races.
#[derive(Debug)]
pub struct InstanceLock {
    path: PathBuf,
    file: File,
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let same_file = self
                .file
                .metadata()
                .ok()
                .zip(fs::metadata(&self.path).ok())
                .is_some_and(|(fd_meta, path_meta)| {
                    fd_meta.dev() == path_meta.dev() && fd_meta.ino() == path_meta.ino()
                });
            if same_file {
                let _ = fs::remove_file(&self.path);
            }
        }
        let _ = self.file.unlock();
        #[cfg(not(unix))]
        {
            let _ = fs::remove_file(&self.path);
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

    pub fn recovery_path(&self) -> PathBuf {
        self.root.join("recovery.json")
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
                        path: lock_path,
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

    pub fn has_recovery(&self) -> bool {
        self.recovery_path().is_file()
    }

    /// Retain an unopened snapshot beside the next autosave. Preserve its
    /// directory so relative media locators still identify the same files.
    pub fn preserve_recovery(&self) -> Result<PathBuf> {
        let bytes = read_bounded(&self.recovery_path(), MAX_RECOVERY_BYTES)?;
        let at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let path = self.root.join(format!("recovery-{at}.json"));
        publish_atomic_bytes(&path, MAX_RECOVERY_BYTES, &bytes, WriteMode::CreateNew)?;
        Ok(path)
    }

    pub fn clear_recovery(&self) -> Result<()> {
        let path = self.recovery_path();
        match fs::remove_file(&path) {
            Ok(()) => {
                sync_directory(self.root());
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e).with_context(|| format!("Removing {}", path.display())),
        }
    }
}

/// Automatic recordings occupy a namespace separate from the user's named takes,
/// even when the application session directory is the project directory.
const JOURNAL_DIRECTORY: &str = "cadence-journals";

pub fn journal_directory(takes_dir: &Path) -> PathBuf {
    takes_dir.join(JOURNAL_DIRECTORY)
}

pub fn is_journal_destination(path: &Path) -> bool {
    path.parent()
        .and_then(Path::file_name)
        .is_some_and(|dir| dir.eq_ignore_ascii_case(JOURNAL_DIRECTORY))
}

pub fn validate_take_destination(path: &Path) -> Result<()> {
    ensure!(
        !is_journal_destination(path),
        "Choose a path outside the automatic journal directory for Save Take"
    );
    Ok(())
}

// A source name alone never authorizes deletion. Bind the name to the file
// created by the writer, including its birth time to protect reused inodes.
#[cfg(unix)]
fn journal_name(meta: &fs::Metadata) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let born = meta
        .created()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!(
        "take-{born:020}-{:x}-{:x}.take.jsonl",
        meta.dev(),
        meta.ino()
    ))
}

#[cfg(not(unix))]
fn journal_name(_: &fs::Metadata) -> Option<String> {
    // No portable file ID is available in stable std on these platforms.
    None
}

fn check_journal_directory(dir: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(dir)?.is_dir(),
        "Journal directory must be a real directory: {}",
        dir.display()
    );
    Ok(())
}

/// Open exclusively, then give this same file an identity-bound name without
/// replacing any existing destination. On volumes without hard links or a
/// stable creation time, leave the recording readable and outside retention.
pub fn create_session_journal(takes_dir: &Path) -> Result<(PathBuf, File)> {
    let dir = journal_directory(takes_dir);
    create_dir_all(&dir)?;
    check_journal_directory(&dir)?;
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let pid = std::process::id();
    let seq = TAKE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("recording-{nanos}-{pid}-{seq}.take.jsonl"));
    let file = File::create_new(&path)
        .with_context(|| format!("Creating take journal {}", path.display()))?;
    if let Some(name) = journal_name(&file.metadata()?) {
        let published = dir.join(name);
        if fs::hard_link(&path, &published).is_ok() {
            fs::remove_file(&path)
                .with_context(|| format!("Removing temporary journal link {}", path.display()))?;
            return Ok((published, file));
        }
    }
    Ok((path, file))
}

fn owns_journal(path: &Path) -> Result<bool> {
    let meta = fs::symlink_metadata(path)?;
    Ok(meta.is_file()
        && journal_name(&meta).is_some_and(|name| path.file_name() == Some(name.as_ref())))
}

/// Refuse to unlink a path if a file has been replaced since the scan or seal.
pub fn discard_take_journal(path: &Path) -> Result<()> {
    ensure!(
        is_journal_destination(path),
        "Not an automatic take journal"
    );
    check_journal_directory(path.parent().context("Missing journal directory")?)?;
    ensure!(
        owns_journal(path)?,
        "File identity changed or unavailable, preserved {}",
        path.display()
    );
    fs::remove_file(path).with_context(|| format!("Removing take journal {}", path.display()))
}

/// Retain the latest recording and the newest other automatic journals.
/// Neither unrelated names nor arbitrary files copied to generated paths qualify.
pub fn prune_take_journals(latest: &Path, max_keep: usize) -> Result<usize> {
    const MAX_PRUNE_SCAN_ENTRIES: usize = 4_096;
    ensure!(
        is_journal_destination(latest),
        "Not an automatic take journal"
    );
    let dir = latest.parent().context("Missing journal directory")?;
    check_journal_directory(dir)?;
    ensure!(
        owns_journal(latest)?,
        "File identity unavailable, automatic cleanup skipped for {}",
        latest.display()
    );
    let mut files = Vec::new();
    for (index, entry) in fs::read_dir(dir)
        .with_context(|| format!("Reading journal directory {}", dir.display()))?
        .enumerate()
    {
        ensure!(
            index < MAX_PRUNE_SCAN_ENTRIES,
            "Too many files for safe cleanup in {}",
            dir.display()
        );
        let path = entry?.path();
        if path != latest && owns_journal(&path)? {
            files.push(path);
        }
    }
    let expired = expired_take_journals(latest, max_keep, files.iter())?;
    let count = expired.len();
    for path in expired {
        discard_take_journal(&path)?;
    }
    Ok(count)
}

/// Only host-verified original journals may be candidates for rolling retention.
pub fn expired_take_journals<'a>(
    latest: &Path,
    max_keep: usize,
    owned: impl Iterator<Item = &'a PathBuf>,
) -> Result<Vec<PathBuf>> {
    ensure!(max_keep > 0, "Retention must preserve the latest recording");
    let mut files: Vec<_> = owned
        .filter(|path| path.as_path() != latest && path.parent() == latest.parent())
        .collect();
    files.sort_unstable();
    let remove = files.len().saturating_sub(max_keep - 1);
    Ok(files.into_iter().take(remove).cloned().collect())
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

fn read_lock_pid(path: &Path) -> Option<u32> {
    let bytes = read_bounded(path, 64).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    text.trim().parse::<u32>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishing_a_folder_preserves_late_siblings_and_cleans_failed_stages() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("tracks");
        let result: Result<()> = publish_directory(&target, |stage| {
            fs::write(stage.join("first"), b"ready")?;
            bail!("second file failed")
        });
        assert!(result.is_err());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);

        fs::create_dir(&target).unwrap();
        let result = publish_directory(&target, |stage| {
            fs::write(stage.join("mix"), b"rendered")?;
            fs::write(target.join("mix"), b"other writer")?;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read(target.join("mix")).unwrap(), b"other writer");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn publishing_a_folder_does_not_replace_a_late_symlink() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("tracks");
        let other = root.path().join("other");
        fs::create_dir(&other).unwrap();
        let result = publish_directory(&target, |stage| {
            fs::write(stage.join("mix"), b"audio")?;
            std::os::unix::fs::symlink(&other, &target)?;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read_link(&target).unwrap(), other);
        assert_eq!(fs::read_dir(other).unwrap().count(), 0);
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
    fn session_dir_recovery_presence_tracks_creation_and_removal() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionDir::at(dir.path().join("session"));
        fs::create_dir_all(session.root()).unwrap();

        assert!(!session.has_recovery());
        write_atomic(&session.recovery_path(), MAX_RECOVERY_BYTES, |buf| {
            buf.extend_from_slice(b"{}\n");
            Ok(())
        })
        .unwrap();
        assert!(session.has_recovery());
        session.clear_recovery().unwrap();
        assert!(!session.has_recovery());
    }

    #[test]
    fn journal_cleanup_requires_the_original_file_and_preserves_latest() {
        let root = tempfile::tempdir().unwrap();
        let takes = root.path();
        let (old, file) = create_session_journal(takes).unwrap();
        drop(file);
        let (replaced, file) = create_session_journal(takes).unwrap();
        drop(file);
        write_atomic_bytes(&replaced, 64, b"manual replacement").unwrap();
        let dir = journal_directory(takes);
        let named = dir.join("song.take.jsonl");
        fs::write(&named, b"manual").unwrap();
        let (latest, file) = create_session_journal(takes).unwrap();
        drop(file);
        let copied = takes.join(latest.file_name().unwrap());
        fs::copy(&latest, &copied).unwrap();
        assert!(discard_take_journal(&copied).is_err());
        assert!(discard_take_journal(&replaced).is_err());
        if owns_journal(&latest).unwrap() {
            assert_eq!(prune_take_journals(&latest, 1).unwrap(), 1);
            assert!(!old.exists());
        } else {
            assert!(prune_take_journals(&latest, 1).is_err());
            assert!(old.exists());
        }
        assert!(latest.exists());
        assert!(copied.exists());
        assert_eq!(fs::read(replaced).unwrap(), b"manual replacement");
        assert_eq!(fs::read(named).unwrap(), b"manual");
    }

    #[cfg(unix)]
    #[test]
    fn journal_cleanup_never_follows_a_redirected_directory() {
        let root = tempfile::tempdir().unwrap();
        let takes = root.path();
        let (journal, file) = create_session_journal(takes).unwrap();
        drop(file);
        let dir = journal_directory(takes);
        let moved = takes.join("moved");
        fs::rename(&dir, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &dir).unwrap();
        assert!(create_session_journal(takes).is_err());
        assert!(prune_take_journals(&journal, 1).is_err());
        assert!(discard_take_journal(&journal).is_err());
        assert!(journal.exists());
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

    #[test]
    fn replace_matching_guards_concurrent_modification_and_refuses_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("target.json");
        publish_atomic_bytes(&file, 1024, b"version-1", WriteMode::CreateNew).unwrap();
        let id1 = file_identity(&file).unwrap();

        // Matching identity replaces cleanly.
        publish_atomic_bytes(&file, 1024, b"version-2", WriteMode::ReplaceMatching(id1)).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"version-2");

        // Stale identity aborts and preserves competing bytes.
        assert!(
            publish_atomic_bytes(&file, 1024, b"stale-write", WriteMode::ReplaceMatching(id1))
                .is_err()
        );
        assert_eq!(fs::read(&file).unwrap(), b"version-2");

        // Same-length in-place mutation still changes content hash and aborts replacement.
        let id2 = file_identity(&file).unwrap();
        fs::write(&file, b"version-X").unwrap();
        assert!(
            publish_atomic_bytes(&file, 1024, b"stale-write", WriteMode::ReplaceMatching(id2))
                .is_err()
        );
        assert_eq!(fs::read(&file).unwrap(), b"version-X");

        // Missing file fails ReplaceMatching instead of silently creating.
        fs::remove_file(&file).unwrap();
        assert!(
            publish_atomic_bytes(&file, 1024, b"recreate", WriteMode::ReplaceMatching(id2))
                .is_err()
        );
        assert!(!file.exists());

        #[cfg(unix)]
        {
            let real = dir.path().join("real.json");
            let link = dir.path().join("link.json");
            fs::write(&real, b"protected").unwrap();
            std::os::unix::fs::symlink(&real, &link).unwrap();
            assert!(file_identity(&link).is_err());
            assert!(publish_atomic_bytes(&link, 1024, b"hijack", WriteMode::Replace).is_err());
            assert!(publish_atomic_bytes(&link, 1024, b"hijack", WriteMode::CreateNew).is_err());
            assert!(link.is_symlink());
            assert_eq!(fs::read(&real).unwrap(), b"protected");
        }
    }
}
