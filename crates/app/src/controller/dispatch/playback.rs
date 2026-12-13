use crate::*;
pub(crate) mod document;
pub(crate) mod follow;
pub(crate) mod overrides;
pub(crate) mod perform;
pub(crate) mod preview;
pub(crate) mod sections;
pub(crate) mod transport;

mod transport_actions;

/// Authored changes and their audible publication share one transaction boundary.
pub(in crate::controller) struct Playback {
    doc: Document,
    session: LiveSession,
}

impl Playback {
    pub(in crate::controller) fn new(doc: Document, auto_record: bool) -> Result<Self> {
        let mut live =
            cadence_core::live::Performance::new_with_flags(doc.project(), doc.flags().clone());
        let score =
            live.compile_with_grooves(doc.project(), doc.flags(), None, doc.filter_grooves_bank())?;
        Ok(Self {
            doc,
            session: LiveSession::new(live, score, auto_record),
        })
    }

    pub(in crate::controller) fn document(&self) -> &Document {
        &self.doc
    }
    pub(in crate::controller) fn project(&self) -> &Project {
        self.doc.project()
    }
    pub(in crate::controller) fn live(&self) -> &cadence_core::live::Performance {
        self.session.performance()
    }
}

impl App {
    pub(in crate::controller) fn apply_device_preferences(
        &mut self,
        armed: bool,
        follow: bool,
    ) -> Result<()> {
        self.playback.session.arm_take(armed, self.io.as_ref())?;
        self.playback.session.enable_follow(follow);
        Ok(())
    }

    pub(in crate::controller) fn pause_transport(&mut self) {
        self.playback.session.set_playing(false);
    }

    pub(super) fn set_follow_enabled(&mut self, enabled: bool) -> Outcome {
        self.playback.session.enable_follow(enabled);
        self.describe_follow();
        Outcome::default()
    }

    pub(super) fn toggle_follow(&mut self) -> Outcome {
        self.playback.session.toggle_follow();
        self.describe_follow();
        Outcome::default()
    }

    pub(crate) fn session(&self) -> &LiveSession {
        &self.playback.session
    }

    pub(crate) fn finish_gesture(&mut self) {
        self.playback.doc.break_coalesce();
    }

    pub fn transport(&self) -> &Transport {
        self.playback.session.transport()
    }

    pub fn live(&self) -> &cadence_core::live::Performance {
        self.playback.session.performance()
    }

    pub fn from_here(&self) -> bool {
        self.playback.session.is_from_here_armed()
    }

    pub fn set_from_here(&mut self, enabled: bool) {
        self.playback.session.set_from_here(enabled);
    }

    pub fn last_export_summary(&self) -> Option<&ExportSummary> {
        self.playback.session.last_export()
    }

    pub fn takes(&self) -> &TakeSession {
        self.playback.session.takes()
    }

    /// Configure a directory for streaming auto-recorded session take journals.
    /// When unset (default for pure/headless runs), takes record in memory only.
    pub fn set_session_takes_dir(&mut self, dir: PathBuf) {
        self.playback.session.set_takes_dir(dir);
    }
    /// Snapshot of the currently rolling take, or the most recently sealed take.
    pub fn current_take(&self) -> Option<cadence_core::take::Take> {
        self.playback.session.current_take()
    }
    /// Disk path of the currently open session take journal, if disk-backed.
    pub fn active_take_path(&self) -> Option<&Path> {
        self.takes().active_path()
    }
    /// Disk path of the most recently sealed session take journal, if disk-backed.
    pub fn last_sealed_take_path(&self) -> Option<&Path> {
        self.takes().last_sealed_path()
    }

    /// The working project including the audible browser trial.
    /// Use [`Self::durable_document`] to read what a project save will contain.
    pub fn project(&self) -> &Project {
        self.playback.project()
    }
    /// Live mute and solo flags (saved with the project, outside undo).
    pub fn flags(&self) -> &LiveFlags {
        self.playback.doc.flags()
    }
    /// Increases with every recorded change, undo and redo.
    pub fn revision(&self) -> u64 {
        self.playback.doc.revision()
    }
    pub fn document(&self) -> &Document {
        &self.playback.doc
    }
    pub fn compiled_project(&self) -> &ScoreWindow {
        self.playback.doc.compiled()
    }
    /// The compiled ring score currently heard by the audio engine.
    pub fn audio_project(&self) -> &ScoreWindow {
        self.playback.session.audio_score()
    }
    pub fn audition(&self) -> Option<Audition> {
        self.playback.session.performance().audition
    }
    pub fn is_auditioning(&self) -> bool {
        self.playback.session.performance().audition.is_some()
    }
    pub fn has_preview_audition(&self) -> bool {
        self.playback.session.preview_audition().is_some()
    }
    pub fn is_any_auditioning(&self) -> bool {
        self.playback.session.has_any_audition()
    }
    pub fn has_pending_or_active_audition(&self) -> bool {
        self.is_any_auditioning()
            || (self.is_sample_browser()
                && self.assets.pending_sample_action() == Some(state::SampleIntent::Audition))
    }
    pub fn is_solo_auditioning(&self) -> bool {
        self.playback
            .session
            .performance()
            .audition
            .is_some_and(|a| a.solo)
    }
    pub fn audition_node(&self) -> Option<Id> {
        self.playback.session.performance().audition.map(|a| a.node)
    }
    pub fn scope_rack(&self) -> Option<Id> {
        self.detail_voice_rack_id()
            .filter(|_| self.deck_active())
            .or_else(|| {
                self.sample_deck_focused()
                    .then(|| self.focused_sample_target().map(|(id, _, _)| id))
                    .flatten()
            })
            .or_else(|| self.playback.session.performance().audition.map(|a| a.rack))
            .or_else(|| self.preview_audition_rack())
            .or_else(|| self.selected_voice_rack_id())
    }

    pub fn dirty(&self) -> bool {
        self.playback.doc.dirty()
    }

    pub fn node(&self, id: Id) -> Option<&Node> {
        self.playback.doc.project().node(id)
    }
    pub fn rack(&self, id: Id) -> Option<&Rack> {
        self.playback.doc.project().rack(id)
    }
    pub fn rack_ref(&self, rack: RackRef) -> Option<&Rack> {
        self.playback.doc.project().rack_ref(rack)
    }
    pub fn voice_rack(&self, id: Id) -> Option<&Rack> {
        self.rack(id).filter(|r| r.is_voice())
    }
    pub fn voice_patch(&self, id: Id) -> Option<&RackPatch> {
        self.rack(id).and_then(|r| r.voice_patch())
    }
    pub fn lane(&self, id: Id) -> Option<&Lane> {
        self.playback.doc.project().lane(id)
    }
    /// The placement with `id` on any sheet, as it lies on the song, with its lane.
    /// Returns `None` for missing IDs or explicit silence blocks.
    pub fn placement(&self, id: Id) -> Option<(&Lane, Placement)> {
        let block = self.block(id)?;
        let placement = block.as_play()?.clone();
        Some((self.lane(block.lane)?, placement))
    }
    /// The block (placement or silence) with `id` on any sheet and where it is written.
    /// A section's block lies in every instance of its section: it is given in the one
    /// under the Arrange cursor, otherwise in the section's first.
    pub fn block(&self, id: Id) -> Option<Block> {
        self.lenses().arrange().block(self.project(), id)
    }
    /// The edit that writes `placement`, given as it lies on the song, back where the
    /// placement with its ID is written. A new placement goes on the song.
    pub(crate) fn put_placement(&self, lane: Id, placement: Placement) -> Result<Edit> {
        let home = self
            .block(placement.id)
            .map_or(Home::Song, |block| block.home);
        self.put_placement_in(home, lane, placement)
    }
    /// The edit that sets the clock the placement with `id` reads its node on, and its
    /// offset on that clock.
    pub(crate) fn put_placement_clock(
        &self,
        id: Id,
        phase: PhaseMode,
        offset_steps: i32,
    ) -> Result<Edit> {
        let block = self.block(id).context("Placement missing")?;
        self.playback.doc
            .project()
            .put_block_clock(&block, phase, offset_steps)
            .context("A placement on the song reads the song's clock or restarts · phase is song or restart")
    }
    /// The edit that writes `placement`, given as it lies on the song, to `home`.
    pub(crate) fn put_placement_in(
        &self,
        home: Home,
        lane: Id,
        placement: Placement,
    ) -> Result<Edit> {
        self.playback
            .doc
            .project()
            .put_block(home, lane, placement)
            .context("The section this block belongs to is gone")
    }
    pub fn selected_node_object(&self) -> Option<&Node> {
        self.selected_node().and_then(|id| self.node(id))
    }
    pub fn selected_lane_object(&self) -> Option<&Lane> {
        self.selected_lane().and_then(|id| self.lane(id))
    }
    pub fn selected_rack_object(&self) -> Option<&Rack> {
        self.rack_ref(self.selected_rack())
    }
    pub fn resolve_node(&self, id: Id, time: i64) -> Result<NodeValue> {
        self.playback.doc.project().evaluate_node(id, time)
    }
    pub fn node_period(&self, id: Id) -> usize {
        self.playback.doc.project().node_period(id).unwrap_or(1) as usize
    }
    pub fn consumers(&self, id: Id) -> Vec<Consumer> {
        self.playback.doc.project().consumers(id)
    }
}

impl App {
    /// Install the host's explicit instrument preset catalog.
    pub fn set_preset_catalog(&mut self, presets: PresetCatalog) {
        self.assets.install_presets(presets);
    }

    /// Publish one compiled bank to the document and the live mixer together.
    pub fn set_filter_grooves(
        &mut self,
        catalog: cadence_core::filter_patterns::FilterGrooveCatalog,
    ) {
        self.assets.install_grooves(catalog);
        self.publish_grooves();
    }

    fn publish_grooves(&mut self) {
        let bank = self.filter_grooves().compiled_bank();
        self.playback.doc.set_filter_grooves_bank(Arc::clone(&bank));
        self.playback.session.set_filter_grooves(bank);
    }

    pub(crate) fn refresh_catalogs(&mut self, reason: state::CatalogRefresh) {
        let previous = self.assets.groove_generation();
        self.assets.refresh(
            reason,
            self.io.as_ref(),
            self.playback.doc.save_path(),
            self.playback.doc.asset_base(),
            self.hardware.config(),
        );
        if self.assets.groove_generation() != previous {
            self.publish_grooves();
        }
    }
}
