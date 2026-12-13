//! Take file prompts and publication across the live session and editor.
use crate::confirmation::{ApprovedReplacement, ConfirmAction, TakeDisposition};
use crate::controller::dispatch::ExplicitTake;
use crate::file_hub::{ChosenFile, TakeFile};
use crate::live_session::PendingTake;
use crate::{App, Outcome};
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) enum TakeDestination {
    Proposed(PathBuf),
    Explicit(ExplicitTake),
    Chosen(ChosenFile<TakeFile>),
}

impl App {
    pub(crate) fn suggested_take_path(&self) -> Option<PathBuf> {
        const MAX_CANDIDATES: usize = 10_000;
        let folder = self.document().asset_base().join("takes");
        let stem = crate::slugify(&self.document().authored_project().title, "take", Some(64));
        (1..=MAX_CANDIDATES)
            .map(|n| folder.join(format!("{stem}-{n:03}.take.jsonl")))
            .find(|p| !self.host_io().exists(p))
    }

    pub(in crate::controller::dispatch) fn quick_save_take(&mut self) -> Result<Outcome> {
        let path = self
            .suggested_take_path()
            .context("Choose a different filename in Save Take As")?;
        self.propose_take_save(path)
    }

    pub(crate) fn propose_take_save(&mut self, path: PathBuf) -> Result<Outcome> {
        self.publish_take(TakeDestination::Proposed(path))
    }

    pub(in crate::controller::dispatch) fn save_explicit_take(
        &mut self,
        path: ExplicitTake,
    ) -> Result<Outcome> {
        self.publish_take(TakeDestination::Explicit(path))
    }

    pub(crate) fn save_chosen_take(&mut self, path: ChosenFile<TakeFile>) -> Result<Outcome> {
        self.publish_take(TakeDestination::Chosen(path))
    }

    fn publish_take(&mut self, destination: TakeDestination) -> Result<Outcome> {
        let (target, events) = self.playback.session.publish_take(
            self.io.as_ref(),
            &self.playback.doc,
            destination,
        )?;
        self.set_status(format!(
            "Saved take: {} → {}",
            crate::view::take_description(self.take_bar_count(), events),
            target.display()
        ));
        Ok(Outcome::default())
    }

    pub(in crate::controller::dispatch) fn request_discard_take(&mut self) -> Result<Outcome> {
        self.request_take_change(PendingTake::discard(self.takes()))
    }

    pub(in crate::controller::dispatch) fn load_or_confirm_take(
        &mut self,
        path: PathBuf,
    ) -> Result<Outcome> {
        self.request_take_change(PendingTake::load(self.takes(), path))
    }

    fn request_take_change(&mut self, pending: PendingTake) -> Result<Outcome> {
        if !self.takes().needs_confirmation() {
            return self.change_take(&pending, TakeDisposition::Discard);
        }
        self.set_status(pending.prompt());
        self.open_confirm_overlay(ConfirmAction::Take(Arc::new(pending)));
        Ok(Outcome::default())
    }

    pub(crate) fn confirm_take_change(
        &mut self,
        approval: ApprovedReplacement<PendingTake>,
        disposition: TakeDisposition,
    ) -> Result<Outcome> {
        let pending = approval.plan();
        pending.check(self.takes())?;
        self.change_take(pending, disposition)
    }

    fn change_take(
        &mut self,
        pending: &PendingTake,
        disposition: TakeDisposition,
    ) -> Result<Outcome> {
        let Some(path) = pending.load_path() else {
            let discarded = self.playback.session.discard_take(self.io.as_ref());
            self.set_status(if discarded {
                self.takes()
                    .cleanup_warning()
                    .unwrap_or("Discarded take")
                    .to_owned()
            } else {
                "No take to discard".to_owned()
            });
            return Ok(Outcome::default());
        };
        // Validate the incoming performance before sealing or saving the active one.
        let local = self.document().asset_base().join(path);
        let resolved = if path.is_relative() && !self.io.is_file(path) && self.io.is_file(&local) {
            local
        } else {
            path.to_owned()
        };
        let take = self.io.load_take(&resolved, true)?;
        let bars = take.review()?.bars().len();
        let events = take.events.len();
        self.finish_active_take()?;
        if matches!(disposition, TakeDisposition::Save) {
            self.quick_save_take()?;
        }
        self.go_to_deck(crate::layout::Deck::song(crate::layout::DeckKind::Take))?;
        self.playback.session.load_take(take, resolved.clone());
        self.close_file_hub();
        self.set_status(format!(
            "Loaded take · {} ← {} · mark a range to keep",
            crate::view::take_description(bars, events),
            resolved.display()
        ));
        Ok(Outcome::default())
    }
}
