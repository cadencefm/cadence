//! On-disk JSONL persistence and streaming journal sinks for performance takes (`.take.jsonl`).

use crate::dto::take::{TakeEndDto, TakeEventDto, TakeHeaderDto, TakeMarkDto};
use crate::project::ProjectIdentity;
use anyhow::{bail, ensure, Context, Result};
use cadence_core::store;
use cadence_core::take::{
    validate_take_event_payload, validate_take_header_live_state, Take, TakeEvent, TakeHeader,
    TakeJournalSink, MAX_TAKE_BYTES, TAKE_VERSION,
};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};

/// Reserved tail budget so `{"end":<u64>}\n` always fits within `max_bytes`.
pub const TAKE_END_RESERVE_BYTES: u64 = 64;
/// Bounded command queue depth between host and background disk writer thread.
const JOURNAL_CHANNEL_CAPACITY: usize = 256;

/// Serialize a complete [`Take`] into JSONL bytes (`header`, `events...`, `end`).
pub fn write_take_jsonl(take: &Take) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let header_dto = TakeHeaderDto::from(&take.header);
    serde_json::to_writer(&mut buf, &header_dto)?;
    buf.push(b'\n');
    for event in &take.events {
        let event_dto = TakeEventDto::from(event);
        serde_json::to_writer(&mut buf, &event_dto)?;
        buf.push(b'\n');
    }
    serde_json::to_writer(&mut buf, &TakeEndDto { end: take.end_step })?;
    buf.push(b'\n');
    Ok(buf)
}

/// Atomically save a complete [`Take`] to disk with bounded size checks.
pub fn save_take(path: &Path, take: &Take, mode: store::WriteMode) -> Result<()> {
    store::validate_take_destination(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if parent.try_exists()? {
        let resolved = store::canonicalize(parent)?;
        store::validate_take_destination(
            &resolved.join(path.file_name().context("Take needs a filename")?),
        )?;
    }
    let bytes = write_take_jsonl(take)?;
    store::publish_atomic_bytes(path, MAX_TAKE_BYTES, &bytes, mode)
}

/// Envelope and project identities are independent. An unsupported envelope
/// can have a different layout, including no embedded project at all.
#[derive(Deserialize)]
struct TakeIdentity {
    take: u32,
}

#[derive(Deserialize)]
struct EmbeddedProject {
    project: ProjectIdentity,
}

#[derive(Deserialize)]
struct EventIdentity {
    change: ChangeIdentity,
}

#[derive(Deserialize)]
struct ChangeIdentity {
    project: Option<ProjectIdentity>,
}

fn parse_header(line: &str) -> Result<TakeHeader> {
    let TakeIdentity { take } = serde_json::from_str(line).context("Invalid take header")?;
    ensure!(
        take == TAKE_VERSION,
        "Unsupported take version {take} (expected {TAKE_VERSION})"
    );
    let identity: EmbeddedProject = serde_json::from_str(line).context("Invalid take header")?;
    identity.project.check().context("Take header")?;
    let dto: TakeHeaderDto = serde_json::from_str(line).context("Invalid take header")?;
    let header = TakeHeader::try_from(dto).context("Invalid take header")?;
    header.project.validate()?;
    header.project.validate_flags(&header.flags)?;
    validate_take_header_live_state(&header)?;
    Ok(header)
}

/// Parse and validate a `.take.jsonl` byte stream into a [`Take`].
///
/// Recovery accepts a missing end and an incomplete final JSON record. Complete
/// records must still have a known schema and replay together successfully.
pub fn parse_take_jsonl(bytes: &[u8], recover: bool) -> Result<Take> {
    ensure!(
        bytes.len() as u64 <= MAX_TAKE_BYTES,
        "Take exceeds {MAX_TAKE_BYTES} byte limit"
    );
    let text = match std::str::from_utf8(bytes) {
        Err(err) if recover && err.error_len().is_none() => {
            std::str::from_utf8(&bytes[..err.valid_up_to()])
        }
        result => result,
    }
    .context("Take is not valid UTF-8")?;
    let mut lines = text.lines();
    let header = parse_header(lines.next().context("Take is empty")?)?;

    let mut events = Vec::new();
    let mut end = None;
    let mut last_mark = header.start_step;
    let mut remaining = lines.enumerate().peekable();
    while let Some((idx, line)) = remaining.next() {
        if line.trim().is_empty() {
            continue;
        }
        if end.is_some() {
            bail!("Take line {}: trailing data after end record", idx + 2);
        }
        if let Ok(done) = serde_json::from_str::<TakeEndDto>(line) {
            ensure!(
                done.end >= header.start_step,
                "Take end {} precedes start {}",
                done.end,
                header.start_step
            );
            ensure!(
                events.last().is_none_or(|e: &TakeEvent| e.at <= done.end),
                "Take end precedes its last event"
            );
            end = Some(done.end);
            continue;
        }
        if let Ok(mark) = serde_json::from_str::<TakeMarkDto>(line) {
            if mark.mark >= last_mark {
                last_mark = mark.mark;
            }
            continue;
        }
        // A torn write may leave incomplete JSON. A complete replacement
        // with another schema must never be recovered as an earlier song.
        let location = || format!("Take line {}", idx + 2);
        let identity = match serde_json::from_str::<EventIdentity>(line) {
            Err(e) if recover && remaining.peek().is_none() && (e.is_eof() || e.is_syntax()) => {
                break
            }
            result => result.with_context(location)?,
        };
        if let Some(project) = identity.change.project {
            project.check().with_context(location)?;
        }
        let event = serde_json::from_str::<TakeEventDto>(line)
            .map_err(anyhow::Error::from)
            .and_then(TakeEvent::try_from)
            .with_context(location)?;
        ensure!(
            events.last().is_none_or(|e: &TakeEvent| e.at <= event.at)
                && event.at >= header.start_step,
            "Take events must be in order and after the take starts"
        );
        validate_take_event_payload(&event).with_context(location)?;
        events.push(event);
    }
    let end_step = match end {
        Some(step) => step,
        None if recover => {
            let last_event = events.last().map_or(header.start_step, |e| e.at);
            let first_end = header
                .start_step
                .checked_add(1)
                .context("Take start exceeds the recoverable range")?;
            last_mark.max(last_event).max(first_end)
        }
        None => bail!("Take has no end; it was not stopped cleanly"),
    };
    let take = Take {
        header,
        events,
        end_step,
    };
    take.states()?;
    Ok(take)
}

/// Strictly load a sealed `.take.jsonl` file from disk.
pub fn load_take(path: &Path) -> Result<Take> {
    let bytes = store::read_bounded(path, MAX_TAKE_BYTES)?;
    parse_take_jsonl(&bytes, false)
}

/// Crash-tolerant loader for unsealed session take journals on disk.
pub fn load_take_recover(path: &Path) -> Result<Take> {
    let bytes = store::read_bounded(path, MAX_TAKE_BYTES)?;
    parse_take_jsonl(&bytes, true)
}

// ─── Shared Synchronous JSONL Line Budget ───────────────────────────────────

struct JsonlLineBudget {
    bytes_written: u64,
    max_bytes: u64,
    capped: bool,
}

impl JsonlLineBudget {
    fn new(max_bytes: u64) -> Self {
        Self {
            bytes_written: 0,
            max_bytes,
            capped: false,
        }
    }

    fn encode_body_line<T: Serialize>(&mut self, value: &T) -> Option<Vec<u8>> {
        if self.capped {
            return None;
        }
        let body_limit = self.max_bytes.saturating_sub(TAKE_END_RESERVE_BYTES);
        let mut line = Vec::with_capacity(256);
        if serde_json::to_writer(&mut line, value).is_err() {
            self.capped = true;
            return None;
        }
        line.push(b'\n');
        let len = line.len() as u64;
        if self.bytes_written.saturating_add(len) > body_limit {
            self.capped = true;
            return None;
        }
        self.bytes_written = self.bytes_written.saturating_add(len);
        Some(line)
    }

    fn encode_end_line(&self, end_step: u64) -> Result<Vec<u8>> {
        ensure!(
            self.bytes_written != 0,
            "Cannot seal a take without a header"
        );
        let mut line = serde_json::to_vec(&TakeEndDto { end: end_step })?;
        line.push(b'\n');
        ensure!(
            self.bytes_written.saturating_add(line.len() as u64) <= self.max_bytes,
            "Take end exceeds journal capacity"
        );
        Ok(line)
    }
}

// ─── Background-Thread Disk JSONL Sink ──────────────────────────────────────

enum DiskCmd {
    WriteLine(Vec<u8>),
    Seal(Vec<u8>),
    Discard,
}

/// Streaming disk-backed [`TakeJournalSink`] that encodes JSONL lines once with
/// exact synchronous byte-cap enforcement and flushes disk writes on a dedicated
/// background thread so UI/audio paths never block on filesystem I/O.
pub struct DiskJournalSink {
    tx: Option<SyncSender<DiskCmd>>,
    budget: JsonlLineBudget,
    handle: Option<JoinHandle<Result<()>>>,
}

impl DiskJournalSink {
    pub fn spawn(path: PathBuf) -> Result<Self> {
        Self::spawn_with_limit(path, MAX_TAKE_BYTES)
    }

    pub fn spawn_with_limit(path: PathBuf, max_bytes: u64) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .with_context(|| format!("Creating take directory {}", parent.display()))?;
        }
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .with_context(|| format!("Opening take journal {}", path.display()))?;
        Self::start(path, file, max_bytes)
    }

    fn start(path: PathBuf, file: fs::File, max_bytes: u64) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<DiskCmd>(JOURNAL_CHANNEL_CAPACITY);
        let worker_path = path;
        let handle = thread::Builder::new()
            .name("cadence-take-journal".into())
            .spawn(move || -> Result<()> {
                let mut writer = BufWriter::new(file);
                let mut discarded = false;
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        DiskCmd::WriteLine(line) => {
                            writer.write_all(&line)?;
                            writer.flush()?;
                        }
                        DiskCmd::Seal(line) => {
                            writer.write_all(&line)?;
                            writer.flush()?;
                            writer.get_ref().sync_data()?;
                            break;
                        }
                        DiskCmd::Discard => {
                            discarded = true;
                            break;
                        }
                    }
                }
                // The writer can outlive the directory entry. A replacement at
                // the original path is neither this recording nor ours to remove.
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    let original = writer.get_ref().metadata()?;
                    let current = fs::symlink_metadata(&worker_path)?;
                    ensure!(
                        current.is_file()
                            && current.dev() == original.dev()
                            && current.ino() == original.ino(),
                        "Journal file changed at {}",
                        worker_path.display()
                    );
                }
                #[cfg(not(unix))]
                if discarded {
                    let original = writer.get_ref().metadata()?;
                    let current = fs::symlink_metadata(&worker_path)?;
                    ensure!(
                        current.is_file() && current.created()? == original.created()?,
                        "Journal file changed at {}",
                        worker_path.display()
                    );
                }
                drop(writer);
                if discarded {
                    fs::remove_file(&worker_path)
                        .with_context(|| format!("Discarding take {}", worker_path.display()))?;
                }
                Ok(())
            })
            .context("Spawning take journal writer thread")?;
        Ok(Self {
            tx: Some(tx),
            budget: JsonlLineBudget::new(max_bytes),
            handle: Some(handle),
        })
    }

    /// Only the byte budget stops in-memory capture. A disconnected writer
    /// reports its I/O error when joined, including events accepted after it failed.
    fn append(&mut self, record: &impl Serialize) -> bool {
        let Some(line) = self.budget.encode_body_line(record) else {
            return false;
        };
        if let Some(tx) = &self.tx {
            let _ = tx.send(DiskCmd::WriteLine(line));
        }
        true
    }

    fn finish(mut self, cmd: DiskCmd) -> Result<()> {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            match handle.join() {
                Ok(res) => res?,
                Err(_) => bail!("Take journal writer thread panicked"),
            }
        }
        Ok(())
    }
}

impl Drop for DiskJournalSink {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl TakeJournalSink for DiskJournalSink {
    fn write_header(&mut self, header: &TakeHeader) -> bool {
        self.append(&TakeHeaderDto::from(header))
    }

    fn write_event(&mut self, event: &TakeEvent) -> bool {
        self.append(&TakeEventDto::from(event))
    }

    fn write_mark(&mut self, step: u64) -> bool {
        let Some(line) = self.budget.encode_body_line(&TakeMarkDto { mark: step }) else {
            return false;
        };
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(DiskCmd::WriteLine(line));
        }
        true
    }

    fn is_capped(&self) -> bool {
        self.budget.capped
    }

    fn seal(self: Box<Self>, end_step: u64) -> Result<()> {
        let end_line = self.budget.encode_end_line(end_step)?;
        (*self).finish(DiskCmd::Seal(end_line))
    }

    fn discard(self: Box<Self>) -> Result<()> {
        (*self).finish(DiskCmd::Discard)
    }
}

/// Allocate the session journal and give the writer the very same file handle.
pub fn create_session_journal(takes_dir: &Path) -> Result<(PathBuf, Box<dyn TakeJournalSink>)> {
    let (path, file) = store::create_session_journal(takes_dir)?;
    let sink = DiskJournalSink::start(path.clone(), file, MAX_TAKE_BYTES)?;
    Ok((path, Box::new(sink)))
}

/// Open the default background-thread disk JSONL journal sink for `path`.
pub fn open_disk_journal_sink(path: PathBuf) -> Result<Box<dyn TakeJournalSink>> {
    Ok(Box::new(DiskJournalSink::spawn(path)?))
}

/// Open a background-thread disk JSONL journal sink with an explicit byte limit.
pub fn open_disk_journal_sink_with_limit(
    path: PathBuf,
    max_bytes: u64,
) -> Result<Box<dyn TakeJournalSink>> {
    Ok(Box::new(DiskJournalSink::spawn_with_limit(
        path, max_bytes,
    )?))
}

// ─── Pure In-Memory JSONL Sink (for Virtual HostIo & Byte-Cap Tests) ────────

type SealBytesCallback = Box<dyn FnOnce(Vec<u8>) -> Result<()> + Send>;

/// In-memory [`TakeJournalSink`] that encodes exact `.take.jsonl` bytes with
/// synchronous byte-cap enforcement and delivers them to `on_seal`.
pub struct MemoryJsonlSink {
    buf: Vec<u8>,
    budget: JsonlLineBudget,
    on_seal: Option<SealBytesCallback>,
}

impl Default for MemoryJsonlSink {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryJsonlSink {
    pub fn new() -> Self {
        Self {
            buf: Vec::new(),
            budget: JsonlLineBudget::new(MAX_TAKE_BYTES),
            on_seal: None,
        }
    }

    pub fn with_on_seal<F>(on_seal: F) -> Self
    where
        F: FnOnce(Vec<u8>) -> Result<()> + Send + 'static,
    {
        Self {
            buf: Vec::new(),
            budget: JsonlLineBudget::new(MAX_TAKE_BYTES),
            on_seal: Some(Box::new(on_seal)),
        }
    }

    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.budget = JsonlLineBudget::new(max_bytes);
        self
    }

    fn append(&mut self, record: &impl Serialize) -> bool {
        let Some(line) = self.budget.encode_body_line(record) else {
            return false;
        };
        self.buf.extend_from_slice(&line);
        true
    }
}

impl TakeJournalSink for MemoryJsonlSink {
    fn write_header(&mut self, header: &TakeHeader) -> bool {
        self.append(&TakeHeaderDto::from(header))
    }

    fn write_event(&mut self, event: &TakeEvent) -> bool {
        self.append(&TakeEventDto::from(event))
    }

    fn write_mark(&mut self, step: u64) -> bool {
        self.append(&TakeMarkDto { mark: step })
    }

    fn is_capped(&self) -> bool {
        self.budget.capped
    }

    fn seal(mut self: Box<Self>, end_step: u64) -> Result<()> {
        self.buf
            .extend_from_slice(&self.budget.encode_end_line(end_step)?);
        if let Some(cb) = self.on_seal.take() {
            cb(self.buf)?;
        }
        Ok(())
    }

    fn discard(self: Box<Self>) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{LiveFlags, Project};
    use cadence_core::take::{TakeJournal, TakeSealError};
    use std::io::{Error, ErrorKind};

    #[cfg(unix)]
    #[test]
    fn writer_never_seals_or_discards_a_different_file_at_its_path() {
        let root = tempfile::tempdir().unwrap();
        for discard in [false, true] {
            let (path, sink) = create_session_journal(root.path()).unwrap();
            let mut journal = TakeJournal::open_with_sink(
                Some(path.clone()),
                Some(sink),
                &Project::demo(),
                &LiveFlags::default(),
                &[],
                0,
                None,
                Vec::new(),
            )
            .unwrap();
            journal.advance_to(16);
            store::write_atomic_bytes(&path, 64, b"replacement").unwrap();
            if discard {
                assert!(journal.discard().is_err());
            } else {
                let TakeSealError::Write { take, .. } = journal.seal(16).unwrap_err() else {
                    panic!("A replaced journal needs recovery");
                };
                assert_eq!(take.end_step, 16);
            }
            assert_eq!(store::read_bounded(&path, 64).unwrap(), b"replacement");
        }
    }

    #[test]
    fn writer_disconnect_preserves_events_after_the_last_flushed_line() {
        let (tx, rx) = mpsc::sync_channel(0);
        let handle = thread::spawn(move || {
            assert!(matches!(rx.recv(), Ok(DiskCmd::WriteLine(_))));
            Err(Error::from(ErrorKind::StorageFull).into())
        });
        let sink = DiskJournalSink {
            tx: Some(tx),
            budget: JsonlLineBudget::new(MAX_TAKE_BYTES),
            handle: Some(handle),
        };
        let project = Project::demo();
        let flags = LiveFlags::default();
        let mut journal = TakeJournal::open_with_sink(
            None,
            Some(Box::new(sink)),
            &project,
            &flags,
            &[],
            0,
            None,
            Vec::new(),
        )
        .unwrap();
        journal.record_flags(4, flags.clone(), "first");
        journal.advance_to(16);
        journal.record_flags(20, flags, "second");
        let TakeSealError::Write { source, take } = journal.seal(24).unwrap_err() else {
            panic!("A failed writer must return the recorded performance");
        };
        assert_eq!(
            source.downcast_ref::<Error>().unwrap().kind(),
            ErrorKind::StorageFull
        );
        let recovered = parse_take_jsonl(&write_take_jsonl(&take).unwrap(), false).unwrap();
        assert_eq!(recovered.end_step, 24);
        assert_eq!(recovered.events.len(), 2);
        assert_eq!(recovered.events[0].at, 4);
        assert_eq!(recovered.events[1].at, 20);
    }
}
