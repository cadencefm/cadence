use crate::*;
pub(crate) mod arrangement;
mod authoring;
pub(crate) mod browser;
pub(crate) mod clipboard;
pub(crate) mod editing;
pub(crate) mod file_hub;
pub(crate) mod groove_browser;
pub(crate) mod input;
mod macros;
pub(crate) mod navigation;
pub mod phrase_bloom;
pub(crate) mod picker;
pub mod pointer;
pub(crate) mod preset_browser;
pub mod rack;
pub mod radial;
pub(crate) mod sample_deck;
pub mod selection;
pub(crate) mod song_props;
pub(crate) mod value_editor;
pub(crate) mod workspace;
pub(crate) mod zones;

/// Keyboard input, the addressed lenses and the overlay stack share focus.
pub(super) struct Editor {
    workspace: WorkspaceController,
    overlays: OverlayStack,
    input: Input,
}

impl Editor {
    pub(super) fn new(project: &Project) -> Self {
        Self {
            workspace: WorkspaceController::new(project),
            overlays: OverlayStack::default(),
            input: Input::default(),
        }
    }

    pub(super) fn close_help(&mut self) {
        self.overlays.close_help();
    }

    pub(super) fn inspect_definition(&mut self) {
        self.workspace.begin_definition();
        self.workspace.clear_material_query();
    }

    pub(super) fn repair_score_event(&mut self, doc: &Document) {
        self.workspace.repair_score_event(doc);
    }

    pub(super) fn show_rack_tab(&mut self, project: &Project, tab: RackTab) {
        self.workspace.show_rack_tab(project, tab);
    }

    pub(super) fn change_graph_mode(&mut self, mode: GraphMode) {
        self.workspace.change_graph_mode(mode);
    }

    pub(super) fn focus_macro(&mut self, project: &Project, index: u8, binding: Option<usize>) {
        self.workspace.focus_macro(project, index.into(), binding);
    }

    pub(super) fn reveal_trial(&mut self, at: workspace::RackCheckpoint, patch: &RackPatch) {
        self.workspace.preview_rack_patch(at, patch);
    }

    pub(super) fn follow_lane_edit(&mut self, project: &Project, lane: Id, row: usize) {
        let index = project
            .lanes
            .iter()
            .position(|l| l.id == lane)
            .unwrap_or(row);
        self.workspace.bank_lane_at(project, index);
    }

    pub(super) fn focus_loaded_patch(&mut self, project: &Project, rack: Id) {
        self.workspace.select_panel_slot(project, rack, 0);
    }

    pub(super) fn promote_created_rack(&mut self, rack: Id) {
        self.workspace.promote_created_rack(RackRef::Rack(rack));
    }

    pub(super) fn reveal_added_module(
        &mut self,
        project: &Project,
        rack: Id,
        zone: u16,
        module: u16,
    ) {
        self.workspace
            .reveal_added_module(project, rack, zone, module);
    }

    pub(super) fn reset_rack_controls(&mut self, rack: Id) {
        self.workspace.reset_rack_controls(rack);
    }

    pub(super) fn focus_patchbay_cable(
        &mut self,
        project: &Project,
        rack: Id,
        zone: u16,
        cable: u16,
    ) {
        self.workspace
            .select_patchbay_cable(project, rack, zone, cable);
    }

    pub(super) fn focus_sliced_block(&mut self, lane: Id, placement: Id, node: Id) {
        self.workspace.focus_block(lane, placement, Some(node));
    }

    pub(super) fn follow_slice(&mut self, frame: usize, frames: usize) {
        self.workspace.seek_sample(frame, frames);
    }

    pub(super) fn reconcile_sample_length(&mut self, frames: usize) {
        self.workspace.reconcile_sample_length(frames);
    }

    pub(super) fn rebind_song(&mut self, previous: &Project, next: &Project) {
        self.workspace.rebind_materials(previous, next);
    }
}

impl App {
    pub(crate) fn choose_node(&mut self, node: Option<Id>) {
        self.editor.workspace.select_node(node);
    }

    pub(crate) fn select_lane(&mut self, lane: Option<Id>) {
        self.editor.workspace.select_lane(lane);
    }

    pub(crate) fn set_selected_placement(&mut self, placement: Option<Id>) {
        self.editor.workspace.select_placement(placement);
    }

    pub(crate) fn set_score_inline(&mut self, target: ScoreInlineFocus) {
        self.editor.workspace.set_score_inline(target);
    }

    pub(crate) fn focus_score_block(&mut self, id: Id, step: u32) -> Result<()> {
        self.editor
            .workspace
            .focus_score_block(self.playback.project(), id, step)
    }

    pub(crate) fn step_macro(&mut self, delta: isize) {
        self.editor
            .workspace
            .step_macro(self.playback.project(), delta);
    }

    pub(crate) fn sync_mixer_scroll(&mut self) {
        self.editor.workspace.sync_mixer(self.playback.project());
    }

    pub(crate) fn clamp_mixer_slot(&mut self) {
        self.editor
            .workspace
            .repair_mixer_slot(self.playback.project());
    }

    pub(crate) fn align_score_page(&mut self, start: usize) {
        self.editor.workspace.align_score_page(start);
    }

    pub(crate) fn follow_changed_cursors(&mut self, before: &workspace::ViewportAnchors) {
        self.editor.workspace.follow_changed_cursors(before);
    }

    pub(crate) fn follow_overlay_cursor(&mut self) {
        self.editor.overlays.follow_cursor();
        if self.is_arrangement_inspection() {
            self.editor.workspace.scroll_inspection(None);
        }
    }

    pub(crate) fn repair_settings(&mut self) {
        self.editor.overlays.repair_settings(self.hardware.config());
    }

    pub(crate) fn cancel_confirmation(&mut self) {
        self.take_confirmation();
    }

    pub(crate) fn take_confirmation(&mut self) -> Option<ConfirmAction> {
        self.editor.overlays.take_confirm()
    }

    pub(crate) fn restart_sample_viewport(&mut self) {
        self.editor.workspace.restart_sample();
    }

    pub(crate) fn select_zone_by_id(
        &mut self,
        rack: Id,
        zone: u16,
        tab: Option<RackTab>,
    ) -> Result<()> {
        self.editor
            .workspace
            .select_zone(
                self.playback.project(),
                rack,
                workspace::ZoneChoice::Id(zone),
                tab,
            )
            .context("Zone missing")?;
        Ok(())
    }

    pub(crate) fn reveal_cable(&mut self, rack: Id, zone: u16, cable: u16) -> bool {
        self.editor
            .workspace
            .reveal_cable(self.playback.project(), rack, zone, cable)
    }

    pub(crate) fn reveal_signal_source(
        &mut self,
        tile: Option<layout::TileId>,
        col: usize,
        row: usize,
    ) -> bool {
        self.editor.workspace.reveal_signal_source(tile, col, row)
    }

    pub(crate) fn close_file_hub(&mut self) {
        self.editor.overlays.close_file_hub();
    }

    pub(super) fn resume_saved_hub(&mut self) -> Option<confirmation::AfterProjectSave> {
        self.editor
            .overlays
            .take_file_hub()
            .and_then(|mut hub| hub.take_after_save())
    }

    pub(super) fn reset_editor_for_document(&mut self) {
        self.editor
            .workspace
            .reset_for_document(self.playback.project());
        self.end_pointer_drag();
        self.dismiss_transient_modals();
        self.editor.input.reset_document_context();
        self.normalize_focus();
        self.select_at_cursor();
    }

    pub(super) fn restore_history_focus(
        &mut self,
        previous: &Project,
        saved: Option<workspace::Selection>,
        step: HistoryStep,
    ) {
        self.editor.rebind_song(previous, self.playback.project());
        self.sync_selection_from_focused_tile();
        let restored = saved.is_some_and(|selection| {
            self.editor.workspace.restore_history_selection(
                selection,
                self.playback.project(),
                previous,
                step,
            )
        });
        self.normalize_focus();
        if !restored && self.arrange_canvas_focused() && self.selected_lane().is_some() {
            self.select_at_cursor();
        }
    }

    pub(super) fn focus_material_replacement(&mut self, id: Id) {
        self.editor.workspace.focus_material_replacement(id);
    }

    pub(super) fn suspend_trial(&mut self) -> Result<Option<state::SuspendedBrowser>> {
        self.editor
            .overlays
            .suspend_browser(self.playback.document())
    }

    pub(super) fn resume_trial(&mut self, browser: state::SuspendedBrowser) {
        browser.resume(&mut self.editor.overlays);
    }

    pub(super) fn swap_trial_cursor(
        &mut self,
        at: workspace::RackCheckpoint,
    ) -> Option<workspace::RackCheckpoint> {
        self.editor.workspace.swap_rack_preview(at)
    }

    pub(super) fn report_trial(
        &mut self,
        result: Result<Option<String>, String>,
        is_original: bool,
    ) {
        match result {
            Ok(name) => {
                if let Some(name) = &name {
                    self.set_status(format!("Previewing '{name}'"));
                }
                self.editor.overlays.record_preview(is_original, name);
            }
            Err(message) => {
                self.set_status(format!("Preview unavailable: {message}"));
                self.editor.overlays.record_preview_error(message);
            }
        }
    }

    pub(crate) fn lenses(&self) -> &WorkspaceController {
        &self.editor.workspace
    }

    pub(crate) fn overlays(&self) -> &OverlayStack {
        &self.editor.overlays
    }

    pub(crate) fn input(&self) -> &Input {
        &self.editor.input
    }

    /// Authoritative `RackUiState` for Voice Rack `rack_id`, read directly from the owning tile.
    pub(crate) fn rack_ui_for(&self, rack_id: Id) -> &RackUiState {
        self.editor.workspace.rack_ui_for_rack(rack_id)
    }

    pub fn mixer_ui(&self) -> &MixerUiState {
        self.editor.workspace.mixer()
    }

    pub fn mixer_viewport_context(&self, tile: layout::TileId) -> Option<(view::ListZoom, usize)> {
        let deck = self.editor.workspace.lens_at(DeckKind::Mixer, Some(tile))?;
        Some((
            deck.state.mixer.zoom(),
            self.playback.project().racks.len() + 1,
        ))
    }

    pub fn set_mixer_viewport(&mut self, tile: layout::TileId, capacity: view::MixerCapacity) {
        self.editor.workspace.update_mixer_viewport(tile, capacity);
    }

    /// Reconcile cursor windows once all visible tiles have received their dimensions.
    pub fn sync_viewport_metrics(&mut self) {
        self.editor.workspace.invalidate_score_page();
        let page_steps = self.arrange_page_steps();
        self.set_arrange_page_size(page_steps);
        self.sync_viewports();
    }

    pub(crate) fn sync_viewports(&mut self) {
        self.sync_arrange_viewport();
        self.sync_mixer_scroll();
    }

    pub fn settings_ui(&self) -> &SettingsUiState {
        self.editor.overlays.settings()
    }

    pub fn help_ui(&self) -> &HelpUiState {
        self.editor.overlays.help()
    }

    pub fn rack_ui(&self) -> &RackUiState {
        self.editor.workspace.rack_ui()
    }

    pub fn sample_ui(&self) -> &SampleDeckUiState {
        self.editor.workspace.sample()
    }

    pub fn score_viewport(&self) -> &layout::ScoreLensState {
        self.editor.workspace.score_state()
    }

    pub fn arrange_ui(&self) -> &ArrangeUiState {
        self.editor.workspace.arrange()
    }

    pub fn detail(&self) -> Detail {
        self.editor.workspace.detail()
    }

    pub fn scope(&self) -> EditScope {
        self.editor.workspace.pattern_scope()
    }

    pub fn set_scope(&mut self, scope: EditScope) {
        self.editor.workspace.set_pattern_scope(scope);
    }

    pub fn selected_node(&self) -> Option<Id> {
        self.editor.workspace.selection().node()
    }

    pub fn selected_lane(&self) -> Option<Id> {
        self.editor.workspace.selection().lane()
    }

    pub fn selected_placement(&self) -> Option<Id> {
        self.editor.workspace.selection().placement()
    }

    pub fn selected_rack(&self) -> RackRef {
        self.editor.workspace.selection().rack()
    }

    pub(crate) fn set_selected_rack(&mut self, rack: RackRef) {
        self.editor.workspace.select_rack(rack);
        self.sync_mixer_scroll();
    }

    pub fn selected_voice_rack_id(&self) -> Option<Id> {
        self.editor.workspace.selection().voice_rack(self.project())
    }

    pub fn cursor(&self) -> usize {
        self.editor.workspace.pattern_state().position.step()
    }

    pub fn set_cursor(&mut self, step: usize) {
        self.focus_material_voice(step, self.note_voice());
    }

    pub(crate) fn focus_material_voice(&mut self, step: usize, voice: usize) {
        self.editor
            .workspace
            .move_material_cursor(self.playback.project(), step, voice);
    }

    pub fn note_voice(&self) -> usize {
        self.editor.workspace.pattern_state().position.voice()
    }

    pub fn set_note_voice(&mut self, voice: usize) {
        self.focus_material_voice(self.cursor(), voice);
    }

    pub fn control_cursor(&self) -> usize {
        self.editor.workspace.control_cursor()
    }

    pub fn set_control_cursor(&mut self, control_cursor: usize) {
        self.editor
            .workspace
            .focus_control(&self.control_descriptors(), control_cursor);
    }

    pub fn source_cursor(&self) -> usize {
        self.editor.workspace.pattern_state().position.source()
    }

    pub fn set_source_cursor(&mut self, source_cursor: usize) {
        self.editor
            .workspace
            .select_source(self.playback.project(), source_cursor);
    }

    pub fn query(&self) -> &str {
        self.bank_ui().query().as_str()
    }

    pub fn set_query(&mut self, query: impl Into<String>) {
        self.editor
            .workspace
            .accept_material_query(query.into().into());
    }

    pub(crate) fn has_preview_browser(&self) -> bool {
        self.editor.overlays.is_preview_browser()
    }
    pub fn palette_view(&self) -> Option<PaletteView> {
        self.overlays().palette().map(palette::PaletteState::view)
    }

    pub(super) fn select_palette_row(&mut self, row: usize, activate: bool) -> Result<Outcome> {
        self.update_palette(|p| p.select(row, activate))
    }

    pub(super) fn handle_palette(&mut self, key: KeyEvent) -> Result<Outcome> {
        self.update_palette(|p| p.handle_key(key))
    }

    fn update_palette(
        &mut self,
        update: impl FnOnce(&mut palette::PaletteState) -> palette::Selection,
    ) -> Result<Outcome> {
        let Some(state) = self.editor.overlays.palette_mut() else {
            return Ok(Outcome::default());
        };
        use palette::Selection;
        let result = update(state);
        if matches!(result, Selection::Continue) {
            return Ok(Outcome::default());
        }
        self.editor.overlays.take_palette();
        match result {
            Selection::Run(command) => return self.apply(command),
            Selection::Cancel => self.set_status("Action Palette closed"),
            Selection::NoMatch(query) if !query.is_empty() => {
                self.set_status(format!("No matching action for '{query}'"))
            }
            _ => {}
        }
        Ok(Outcome::default())
    }

    pub fn command_line(&self) -> Option<&str> {
        self.editor
            .overlays
            .palette()
            .map(palette::PaletteState::query)
    }
    pub fn authoring_view(&self) -> Option<DraftView> {
        self.editor
            .overlays
            .properties()
            .map(|sheet| sheet.view(self.playback.project()))
    }
    pub fn is_authoring(&self) -> bool {
        self.editor.overlays.properties().is_some()
    }
    pub fn is_value_input(&self) -> bool {
        self.editor.overlays.value_input().is_some()
    }
    pub fn search_line(&self) -> Option<&str> {
        self.editor
            .overlays
            .search_query()
            .map(input::MaterialQuery::as_str)
    }
    pub fn show_help(&self) -> bool {
        matches!(
            self.editor.overlays.top(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            })
        )
    }
    pub fn show_settings(&self) -> bool {
        matches!(self.editor.overlays.top(), Some(ActiveOverlay::Settings))
    }
    #[inline]
    pub fn is_compose_halo_active(&self) -> bool {
        self.editor.overlays.is_empty()
            && self.editor.input.mode() == WorkspaceMode::Normal
            && self.editor.workspace.bloom().active()
            && self.normal_scope() == commands::NormalScope::PatternNotes
    }
    #[inline]
    pub fn is_normal(&self) -> bool {
        self.editor.overlays.is_empty() && self.editor.input.mode() == WorkspaceMode::Normal
    }
    #[inline]
    pub fn hovered_context(&self) -> Option<pointer::HoveredContext> {
        self.editor.workspace.hovered_context()
    }
    #[inline]
    pub fn set_hovered_context(&mut self, hovered: Option<pointer::HoveredContext>) {
        self.editor.workspace.set_hover(hovered);
    }
    #[inline]
    pub fn is_hover_suppressed_until_move(&self) -> bool {
        self.editor.workspace.hover_suppressed()
    }
    #[inline]
    pub fn clear_hover_suppression(&mut self) {
        self.editor.workspace.allow_hover();
    }
    pub fn ui_mode_kind(&self) -> view::UiModeKind {
        match self.editor.overlays.top() {
            Some(ActiveOverlay::Radial(r)) if r.leader() == Some(RadialLeader::Stage) => {
                view::UiModeKind::Jam
            }
            Some(_) => view::UiModeKind::Overlay,
            None => match self.editor.input.mode() {
                WorkspaceMode::Normal if self.is_compose_halo_active() => view::UiModeKind::Compose,
                WorkspaceMode::Normal => view::UiModeKind::Normal,
                WorkspaceMode::Jam => view::UiModeKind::Jam,
            },
        }
    }
    pub fn show_inspection(&self) -> bool {
        matches!(
            self.editor.overlays.top(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Inspect | OverlayCard::Assets,
                ..
            })
        )
    }
    pub fn show_assets(&self) -> bool {
        matches!(
            self.editor.overlays.top(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Assets,
                ..
            })
        )
    }
    pub fn in_confirm_mode(&self) -> bool {
        self.editor.overlays.confirm().is_some()
    }
    pub fn is_transport_prefix(&self) -> bool {
        self.radial()
            .is_some_and(|r| r.leader() == Some(RadialLeader::Transport))
    }
    pub fn is_window_prefix(&self) -> bool {
        self.radial()
            .is_some_and(|r| r.leader() == Some(RadialLeader::Window))
    }
    pub fn deck_active(&self) -> bool {
        self.deck_visible() && self.detail() != Detail::None
    }
    /// Whether the Take deck currently has focus.
    pub fn take_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Take)
    }
    /// Whether the Relationship / Patchbay Graph deck currently has focus.
    pub fn graph_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Graph)
    }
    /// Whether the Assignable Project Macros deck currently has focus.
    pub fn macros_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Macros)
    }

    pub fn deck_focused(&self) -> bool {
        self.layout().focused().is_some_and(|d| d.kind.is_object())
    }
    pub fn detail_rack(&self) -> Option<RackRef> {
        match self.detail() {
            Detail::Rack(r) => Some(r),
            _ => None,
        }
    }
    pub fn detail_voice_rack_id(&self) -> Option<Id> {
        match self.detail() {
            Detail::Rack(RackRef::Rack(id)) if self.rack(id).is_some_and(Rack::is_voice) => {
                Some(id)
            }
            _ => None,
        }
    }
    pub(crate) fn active_voice_rack_id(&self) -> Option<Id> {
        if self.deck_focused() {
            self.detail_voice_rack_id()
                .or_else(|| self.selected_voice_rack_id())
        } else {
            self.selected_voice_rack_id()
        }
    }
    pub fn visible_nodes(&self) -> Vec<&Node> {
        self.bank_visible_nodes(self.bank_ui(), true)
    }

    pub(crate) fn material_context(&self) -> workspace::MaterialContext<'_> {
        self.editor
            .workspace
            .material_context(self.playback.project())
    }
    pub(crate) fn focused_material_context(&self) -> Option<workspace::MaterialContext<'_>> {
        (self.pattern_canvas_focused() && self.selected_node().is_some())
            .then(|| self.material_context())
    }
    pub fn current_length(&self) -> usize {
        self.material_context().length()
    }
    pub fn length_of(&self, node: Option<Id>, scope: EditScope) -> usize {
        self.material_context().length_of(node, scope)
    }
    pub fn current_value(&self, step: usize) -> Result<NodeValue> {
        self.value_of(self.selected_node(), self.scope(), step)
    }
    pub fn value_of(&self, node: Option<Id>, scope: EditScope, step: usize) -> Result<NodeValue> {
        self.material_context().value_of(node, scope, step)
    }

    /// Clear all transient modal/overlay session state cleanly back to baseline.
    pub(crate) fn dismiss_transient_modals(&mut self) {
        self.stop_pending_browser_audition();
        self.clear_entry_state();
        self.editor.overlays.clear();
    }

    /// Open a destructive confirmation modal on [`OverlayStack`].
    pub(crate) fn open_confirm_overlay(&mut self, action: ConfirmAction) {
        self.editor.overlays.open_confirm(action);
    }

    /// Present a sheet and its opening message together.
    pub(crate) fn open_sheet_overlay(&mut self, overlay: ActiveOverlay) {
        match &overlay {
            ActiveOverlay::Properties(sheet) => self.set_status(sheet.mode_name()),
            ActiveOverlay::Search { .. } => self.set_status("Filter material"),
            _ => {}
        }
        self.editor.overlays.open_sheet(overlay);
    }

    pub(crate) fn open_card_overlay(&mut self, kind: OverlayCard, scroll: usize) {
        self.set_status(match kind {
            OverlayCard::Help => "Help",
            OverlayCard::Inspect => "Material dependencies",
            OverlayCard::Assets => "Sample readiness",
        });
        self.open_sheet_overlay(ActiveOverlay::Card { kind, scroll });
    }

    pub(in crate::controller) fn open_help_overlay(&mut self, tab: Option<HelpTab>, scroll: usize) {
        let entries = self.studio_shortcuts().help_entries();
        let scroll = self.editor.overlays.prepare_help(entries, tab, scroll);
        self.open_card_overlay(OverlayCard::Help, scroll);
    }
}

impl App {
    /// Supply measured cell capacity before projecting a live or pointer frame.
    pub fn set_inspection_viewport(&mut self, viewport: view::InspectionViewport) {
        if self.editor.overlays.inspection_viewport() != viewport {
            let lines = if self.show_inspection() && self.editor.overlays.card_scroll() != Some(0) {
                self.inspect_overlay_lines()
            } else {
                Vec::new()
            };
            self.editor
                .overlays
                .set_inspection_viewport(viewport, &lines);
        }
    }

    /// Seed both Signal Graph and Composition Graph cursors from the currently active global selection
    /// (so entering `Song Map` immediately illuminates the active signal/material chain).
    pub(crate) fn sync_graph_cursors_from_selection(&mut self, tile: crate::layout::TileId) {
        let signal = self.resolve_signal_follow_cell(&view::GraphTarget::columns(self.project()));
        let composition =
            self.resolve_composition_follow_cell(&view::CompositionTarget::columns(self.project()));
        self.editor
            .workspace
            .seed_graph_cursors(tile, signal, composition);
    }

    /// Snapshot and freeze the active Pattern Notes vertical pitch viewport before a pointer
    /// note edit so consecutive note placements stay pinned under the pointer without jumping.
    pub(crate) fn lock_pattern_pitch_viewport_for_edit(&mut self, midi: Option<u8>) {
        let Some(node_id) = self.selected_node() else {
            return;
        };
        let scope = self.scope();
        if let Some(bounds) = self
            .editor
            .workspace
            .pattern_state()
            .position
            .locked_range(node_id, scope)
        {
            self.editor
                .workspace
                .lock_pitch_range(node_id, scope, bounds, midi);
            return;
        }
        let project = self.project();
        let context = self.material_context();
        let (key_root, _) = context.key_at(self.cursor());
        let length = context.length().max(1);
        let visible_steps = self.pattern_visible_steps_for_zoom(
            length,
            self.editor.workspace.pattern_state().pattern_zoom(),
        );
        let page_start = if self.editor.workspace.pattern_state().pattern_free_pan {
            self.editor
                .workspace
                .pattern_state()
                .pattern_step_scroll
                .min(length.saturating_sub(visible_steps))
        } else {
            ((self.cursor() / visible_steps) * visible_steps).min(length.saturating_sub(1))
        };
        let page_steps = visible_steps.min(length.saturating_sub(page_start)).max(1);
        let mut min_midi = 127u8;
        let mut max_midi = 0u8;
        for step_index in page_start..page_start + page_steps {
            for voice in context.voices_at(step_index) {
                min_midi = min_midi.min(voice.midi);
                max_midi = max_midi.max(voice.midi);
            }
        }
        let node_rack = context.destination().ok().flatten();
        let kit_layout = node_rack.and_then(|id| crate::navigation::kit_zone_layout(project, id));
        if kit_layout.is_none() && self.editor.workspace.bloom().ghosts_visible() {
            let _ = self.collect_sibling_ghost_notes(
                node_id,
                scope,
                self.lenses().material_state().occurrence,
                page_start,
                page_steps,
                (&mut min_midi, &mut max_midi),
            );
        }
        let (lo, hi) =
            view::resolve_notes_pitch_range(min_midi, max_midi, kit_layout.as_ref(), key_root);
        self.editor
            .workspace
            .lock_pitch_range(node_id, scope, (lo, hi), midi);
    }
}
