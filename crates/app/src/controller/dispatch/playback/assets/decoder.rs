//! One active browser selection. Every request to the background decoder
//! has a fresh identity, even when the user returns to the same path.
use super::AssetCatalogs;
use crate::HostIo;
use anyhow::{Context, Result};
use cadence_core::sampler::SampleData;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver, SyncSender},
    Arc,
};
use std::thread;

const DISCONNECTED: &str = "Sample decoder disconnected. Reload or choose another file to retry";

pub(in crate::controller::dispatch) struct ChosenSample {
    pub(in crate::controller::dispatch) sample: Arc<SampleData>,
    pub(in crate::controller::dispatch) locator: String,
    pub(in crate::controller::dispatch) name: String,
}

pub(crate) enum SampleRequest {
    Open(Option<PathBuf>),
    Select(usize),
    Query(String),
    Reload,
    Rescan,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SampleIntent {
    Audition,
    Accept,
}

#[derive(Clone, Debug)]
struct BrowserJob {
    token: u64,
    path: PathBuf,
    label: String,
}
struct BrowserResult {
    job: BrowserJob,
    result: Result<Arc<SampleData>, String>,
}
struct BrowserLoader {
    tx: SyncSender<BrowserJob>,
    rx: Receiver<BrowserResult>,
    active: Arc<AtomicU64>,
}
impl BrowserLoader {
    fn new(io: Arc<dyn HostIo>) -> Result<Self> {
        Self::with_decoder(move |job| {
            io.load_sample_file(&job.path, Some(job.label.clone()))
                .map_err(|error| format!("{error:#}"))
        })
    }
    fn with_decoder(
        decode: impl Fn(&BrowserJob) -> Result<Arc<SampleData>, String> + Send + 'static,
    ) -> Result<Self> {
        let (tx, jobs) = mpsc::sync_channel::<BrowserJob>(1);
        let (results, rx) = mpsc::sync_channel(1);
        let active = Arc::new(AtomicU64::new(0));
        let worker_active = Arc::clone(&active);
        thread::Builder::new()
            .name("cadence-sample-browser".into())
            .spawn(move || {
                while let Ok(job) = jobs.recv() {
                    if worker_active.load(Ordering::Acquire) != job.token {
                        continue;
                    }
                    // A codec panic must not leave a pending acceptance waiting
                    // forever or prevent later files from being browsed.
                    let result =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode(&job)))
                            .unwrap_or_else(|_| {
                                Err(
                            "Sample decoder failed unexpectedly. Choose another file or reload"
                                .into(),
                        )
                            });
                    if worker_active.load(Ordering::Acquire) != job.token {
                        continue;
                    }
                    if results.send(BrowserResult { job, result }).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self { tx, rx, active })
    }
}

#[derive(Default)]
enum Selection {
    #[default]
    Empty,
    Decoding {
        job: BrowserJob,
        submitted: bool,
        intent: Option<SampleIntent>,
    },
    Ready {
        path: PathBuf,
        sample: Arc<SampleData>,
    },
    Failed {
        path: PathBuf,
        message: String,
    },
}

impl Selection {
    fn path(&self) -> Option<&Path> {
        match self {
            Self::Empty => None,
            Self::Decoding { job, .. } => Some(&job.path),
            Self::Ready { path, .. } | Self::Failed { path, .. } => Some(path),
        }
    }
}

#[derive(Default)]
pub(super) struct Decoder {
    worker: Option<BrowserLoader>,
    generation: u64,
    selection: Selection,
}

impl Decoder {
    fn cancel(&mut self) {
        if matches!(self.selection, Selection::Empty) {
            return;
        }
        if let Some(worker) = &self.worker {
            worker.active.store(0, Ordering::Release);
        }
        self.selection = Selection::Empty;
    }

    fn fail(&mut self, message: String) {
        self.worker = None;
        if let Selection::Decoding { job, .. } = &self.selection {
            self.selection = Selection::Failed {
                path: job.path.clone(),
                message,
            };
        }
    }

    fn submit(&mut self, io: &Arc<dyn HostIo>) {
        let Selection::Decoding { job, submitted, .. } = &mut self.selection else {
            return;
        };
        if *submitted {
            return;
        }
        let worker = match &self.worker {
            Some(worker) => worker,
            None => match BrowserLoader::new(Arc::clone(io)) {
                Ok(loader) => self.worker.insert(loader),
                Err(error) => {
                    return self.fail(format!("Could not start sample decoder: {error:#}"))
                }
            },
        };
        worker.active.store(job.token, Ordering::Release);
        match worker.tx.try_send(job.clone()) {
            Ok(()) => *submitted = true,
            Err(mpsc::TrySendError::Full(_)) => {}
            Err(mpsc::TrySendError::Disconnected(_)) => self.fail(DISCONNECTED.into()),
        }
    }

    fn receive(&mut self) -> Option<BrowserResult> {
        let worker = self.worker.as_ref()?;
        loop {
            match worker.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.fail(DISCONNECTED.into());
                    return None;
                }
                Ok(result) => {
                    if matches!(&self.selection,Selection::Decoding{job,..} if job.token==result.job.token&&job.path==result.job.path)
                    {
                        return Some(result);
                    }
                }
            }
        }
    }
}

impl AssetCatalogs {
    pub(crate) fn cancel_sample_selection(&mut self) {
        self.decoder.cancel();
    }

    pub(in crate::controller::dispatch) fn chosen_sample(
        &self,
        io: &dyn HostIo,
    ) -> Result<ChosenSample> {
        let entry = self
            .library
            .selected_entry()
            .context("Choose a sample first")?;
        let sample = self
            .prepared_sample()
            .context("Choose a decodable sample first")?;
        let path = io
            .canonicalize(&entry.path)
            .context("The chosen sample is no longer available. Reload or choose another file")?;
        anyhow::ensure!(
            io.is_file(&path)
                && path == sample.resolved_path
                && self.sample_preview_path() == Some(path.as_path()),
            "Sample selection changed. Reload or choose again"
        );
        let locator = self.portable_sample_locator(io, &path)?;
        Ok(ChosenSample {
            sample: Arc::clone(sample),
            locator,
            name: entry.name.clone(),
        })
    }

    pub(in crate::controller::dispatch) fn browser_audition(
        &self,
    ) -> Result<crate::AuditionRequest> {
        let sample = self
            .prepared_sample()
            .context("Choose a decodable sample to audition")?;
        let path = sample.resolved_path.clone();
        let label = self
            .library
            .selected_entry()
            .map_or_else(|| sample.name.clone(), |e| e.name.clone());
        Ok(crate::AuditionRequest::Browser {
            path,
            sample: Arc::clone(sample),
            label,
        })
    }

    pub(crate) fn prepared_sample(&self) -> Option<&Arc<SampleData>> {
        match &self.decoder.selection {
            Selection::Ready { sample, .. } => Some(sample),
            _ => None,
        }
    }
    pub(crate) fn sample_preview_path(&self) -> Option<&Path> {
        self.decoder.selection.path()
    }

    pub(crate) fn sample_decode_error(&self) -> Option<&str> {
        match &self.decoder.selection {
            Selection::Failed { message, .. } => Some(message),
            _ => None,
        }
    }
    pub(crate) fn sample_loading(&self) -> bool {
        matches!(self.decoder.selection, Selection::Decoding { .. })
    }

    pub(crate) fn pending_sample_action(&self) -> Option<SampleIntent> {
        match self.decoder.selection {
            Selection::Decoding { intent, .. } => intent,
            _ => None,
        }
    }

    /// Acceptance owns the pending action until the selection changes.
    pub(crate) fn defer_sample_action(&mut self, action: SampleIntent) -> bool {
        if let Selection::Decoding { intent, .. } = &mut self.decoder.selection {
            if *intent != Some(SampleIntent::Accept) {
                *intent = Some(action);
            }
            true
        } else {
            false
        }
    }

    pub(crate) fn cancel_sample_audition(&mut self) {
        if let Selection::Decoding { intent, .. } = &mut self.decoder.selection {
            if *intent == Some(SampleIntent::Audition) {
                *intent = None;
            }
        }
    }

    pub(crate) fn request_sample(
        &mut self,
        io: &Arc<dyn HostIo>,
        request: SampleRequest,
    ) -> Result<bool> {
        let reload = matches!(request, SampleRequest::Reload | SampleRequest::Rescan);
        match request {
            SampleRequest::Open(preferred) => {
                self.decoder.cancel();
                if let Some(path) = preferred {
                    let exact = io.canonicalize(&path).unwrap_or(path);
                    let row = self
                        .library
                        .visible_entries()
                        .find(|(_, e)| {
                            e.path == exact || io.canonicalize(&e.path).is_ok_and(|c| c == exact)
                        })
                        .map(|(row, _)| row);
                    if let Some(row) = row {
                        self.library.cursor = row;
                    }
                }
            }
            SampleRequest::Select(row) => {
                if row >= self.library.filtered_count() {
                    return Ok(false);
                }
                self.library.cursor = row;
            }
            SampleRequest::Query(query) => {
                self.update_library(|lib| lib.set_query(query));
                if let Selection::Decoding { intent, .. } = &mut self.decoder.selection {
                    *intent = None;
                }
            }
            SampleRequest::Reload => {}
            SampleRequest::Rescan => {
                self.update_library(|lib| {
                    lib.rescan_with(&crate::host_io::SampleFolders(io.as_ref()))
                });
            }
        }
        let Some(entry) = self.library.selected_entry() else {
            self.decoder.cancel();
            return Ok(true);
        };
        let path = io
            .canonicalize(&entry.path)
            .unwrap_or_else(|_| entry.path.clone());
        if !reload && self.sample_preview_path() == Some(path.as_path()) {
            return Ok(true);
        }
        let label = entry.label.clone();
        self.decoder.cancel();
        if reload {
            self.library.invalidate_decoded_cache();
        } else if let Some(sample) = self.library.cached_canonical(&path) {
            self.decoder.selection = Selection::Ready { path, sample };
            return Ok(true);
        }
        let token = self
            .decoder
            .generation
            .checked_add(1)
            .context("Browser request identity exhausted")?;
        self.decoder.generation = token;
        self.decoder.selection = Selection::Decoding {
            job: BrowserJob { token, path, label },
            submitted: false,
            intent: None,
        };
        self.decoder.submit(io);
        Ok(true)
    }

    /// An old completion must not fill the cache or trigger an action on another row.
    pub(crate) fn poll_sample(&mut self, io: &Arc<dyn HostIo>) -> Option<SampleIntent> {
        let Some(result) = self.decoder.receive() else {
            self.decoder.submit(io);
            return None;
        };
        let path = result.job.path;
        let pending = self.pending_sample_action();
        match result.result {
            Ok(sample) => {
                if sample.resolved_path != path {
                    self.decoder.selection = Selection::Failed {
                        path,
                        message: "Decoded file does not match the requested sample".into(),
                    };
                    return None;
                }
                self.library
                    .cache_prepared_canonical(path.clone(), Arc::clone(&sample));
                self.decoder.selection = Selection::Ready { path, sample };
                pending
            }
            Err(message) => {
                self.decoder.selection = Selection::Failed { path, message };
                None
            }
        }
    }
}

#[cfg(test)]
mod tests;
