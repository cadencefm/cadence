//! Take file destinations and permission to replace the displayed performance.
use crate::apply::ExplicitTake;
use crate::confirmation::{ApprovedReplacement, ConfirmAction, TakeDisposition};
use crate::file_hub::{ChosenFile, TakeFile};
use crate::{App, Outcome};
use anyhow::{ensure, Context, Result};
use cadence_core::store::WriteMode;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, PartialEq)]
enum Change {
    Load(PathBuf),
    Discard,
}

/// Permission is specific to the displayed performance. A growing recording
/// must be reviewed again if additional musical changes have landed.
#[derive(Debug, PartialEq)]
pub(crate) struct PendingTake {
    generation: u64,
    events: Option<usize>,
    change: Change,
}

impl PendingTake {
    pub(crate) fn loading(&self) -> bool {
        matches!(self.change, Change::Load(_))
    }
}

enum Destination {
    Proposed(PathBuf),
    Explicit(ExplicitTake),
    Chosen(ChosenFile<TakeFile>),
}

impl App {
    pub(crate) fn suggested_take_path(&self) -> Option<PathBuf> {
        const MAX_CANDIDATES: usize = 10_000;
        let folder = self.doc.asset_base().join("takes");
        let stem = crate::slugify(&self.doc.authored_project().title, "take", Some(64));
        (1..=MAX_CANDIDATES)
            .map(|n| folder.join(format!("{stem}-{n:03}.take.jsonl")))
            .find(|p| !self.io.exists(p))
    }

    pub(crate) fn quick_save_take(&mut self) -> Result<Outcome> {
        let path = self
            .suggested_take_path()
            .context("Choose a different filename in Save Take As")?;
        self.propose_take_save(path)
    }

    pub(crate) fn propose_take_save(&mut self, path: PathBuf) -> Result<Outcome> {
        self.publish_take(Destination::Proposed(path))
    }

    pub(crate) fn save_explicit_take(&mut self, path: ExplicitTake) -> Result<Outcome> {
        self.publish_take(Destination::Explicit(path))
    }

    pub(crate) fn save_chosen_take(&mut self, path: ChosenFile<TakeFile>) -> Result<Outcome> {
        self.publish_take(Destination::Chosen(path))
    }

    fn publish_take(&mut self, destination: Destination) -> Result<Outcome> {
        // Expanding a short name under takes/ never grants permission to overwrite it.
        let expand = |path: PathBuf, mode| {
            if path.components().count() == 1 && !path.to_string_lossy().ends_with(".jsonl") {
                let name = format!("{}.take.jsonl", path.display());
                (
                    self.doc.asset_base().join("takes").join(name),
                    WriteMode::CreateNew,
                )
            } else {
                (path, mode)
            }
        };
        let (path, authority) = match destination {
            Destination::Proposed(path) => expand(path, WriteMode::CreateNew),
            Destination::Explicit(path) => expand(path.into_path(), WriteMode::Replace),
            Destination::Chosen(path) => (path.into_path(), WriteMode::Replace),
        };
        let target = self.resolve_output_path(&path)?;
        let mode = if self.io.exists(&target) {
            authority
        } else {
            WriteMode::CreateNew
        };
        let take = self.session.takes.save(
            self.io.as_ref(),
            &target,
            mode,
            self.session.perf.next_step,
        )?;
        self.feedback.show(format!(
            "Saved take: {} → {}",
            crate::view::take_description(self.take_bar_count(), take.events.len()),
            target.display()
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn request_discard_take(&mut self) -> Result<Outcome> {
        self.request_take_change(Change::Discard)
    }

    pub(crate) fn load_or_confirm_take(&mut self, path: PathBuf) -> Result<Outcome> {
        self.request_take_change(Change::Load(path))
    }

    fn request_take_change(&mut self, change: Change) -> Result<Outcome> {
        let takes = self.takes();
        if !takes.needs_confirmation() {
            return self.change_take(&change, TakeDisposition::Discard);
        }
        let pending = PendingTake {
            generation: takes.generation(),
            events: takes.event_count(),
            change,
        };
        let message = match &pending.change {
            Change::Load(_) => "Save or discard the current take before loading another".into(),
            Change::Discard => {
                let count = pending.events.unwrap_or_default();
                format!(
                    "Discard unsaved take ({count} event{})?",
                    if count == 1 { "" } else { "s" }
                )
            }
        };
        self.open_confirm_overlay(ConfirmAction::Take(Arc::new(pending)));
        self.feedback.show(message);
        Ok(Outcome::default())
    }

    pub(crate) fn confirm_take_change(
        &mut self,
        approval: ApprovedReplacement<PendingTake>,
        disposition: TakeDisposition,
    ) -> Result<Outcome> {
        let pending = approval.plan();
        ensure!(
            pending.generation == self.takes().generation()
                && pending.events == self.takes().event_count(),
            "Take changed. Review the current performance again."
        );
        self.change_take(&pending.change, disposition)
    }

    fn change_take(&mut self, change: &Change, disposition: TakeDisposition) -> Result<Outcome> {
        match change {
            Change::Discard => {
                let discarded = self
                    .session
                    .takes
                    .discard(self.io.as_ref(), self.session.perf.playing);
                self.feedback.show(if discarded {
                    self.takes()
                        .cleanup_warning()
                        .unwrap_or("Discarded take")
                        .into()
                } else {
                    "No take to discard".into()
                });
            }
            Change::Load(path) => {
                // Validate the incoming performance before sealing or saving the active one.
                let local = self.doc.asset_base().join(path);
                let resolved =
                    if path.is_relative() && !self.io.is_file(path) && self.io.is_file(&local) {
                        local
                    } else {
                        path.clone()
                    };
                let take = self.io.load_take(&resolved, true)?;
                let bars = take.review()?.bars().len();
                let events = take.events.len();
                self.finish_active_take()?;
                if matches!(disposition, TakeDisposition::Save) {
                    self.quick_save_take()?;
                }
                self.go_to_deck(crate::layout::Deck::song(crate::layout::DeckKind::Take))?;
                self.session.takes.load(take, Some(resolved.clone()));
                self.overlays.take_file_hub();
                self.feedback.show(format!(
                    "Loaded take · {} ← {} · mark a range to keep",
                    crate::view::take_description(bars, events),
                    resolved.display()
                ));
            }
        }
        Ok(Outcome::default())
    }
}
