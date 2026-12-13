//! File choices preserve the authority of their source. Approving a take
//! replacement retains the original generation and event count.
use crate::confirmation::{ApprovedReplacement, TakeDisposition};
use crate::controller::dispatch::ExplicitTake;
use crate::file_hub::{ChosenFile, TakeFile};
use crate::live_session::PendingTake;
use crate::{Document, FileLookup};
use anyhow::{Context, Result};
use std::path::PathBuf;

pub(crate) enum TakeDestination {
    Proposed(PathBuf),
    Explicit(ExplicitTake),
    Chosen(ChosenFile<TakeFile>),
}

impl TakeDestination {
    pub(in crate::controller) fn suggested_path(
        document: &Document,
        io: &dyn FileLookup,
    ) -> Result<PathBuf> {
        const MAX_CANDIDATES: usize = 10_000;
        let folder = document.asset_base().join("takes");
        let stem = crate::slugify(&document.authored_project().title, "take", Some(64));
        (1..=MAX_CANDIDATES)
            .map(|n| folder.join(format!("{stem}-{n:03}.take.jsonl")))
            .find(|p| !io.exists(p))
            .context("Choose a different filename in Save Take As")
    }
}

pub(in crate::controller::dispatch) enum TakeRequest {
    Load(PathBuf),
    Discard,
    Approved(ApprovedReplacement<PendingTake>, TakeDisposition),
}

pub(in crate::controller::dispatch) enum TakeChange {
    Confirm(PendingTake),
    Discarded(String),
    Loaded(String),
}
