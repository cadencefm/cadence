//! Sound Rack tile transitions and port selection.
use super::{zoom::Zoom, Workspace, WHEEL_ZOOM_BASE_FACTOR};
use crate::layout::{DeckKind, Target, TileId};
use crate::rack::patchbay_columns;
use crate::state;
use crate::{Id, Project, RackTab};
use cadence_core::mixer::RackRef;
use cadence_core::rack::{ModuleKind, RackPatch, RackZone};

/// Sound Rack deck tab, Panel module pill cursor, Zone cursor, and 2D Patchbay selection/zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackUiState {
    chain_focus: crate::RackChainFocus,
    pub tab: RackTab,
    pub panel_slot: usize,
    pub strip_scroll: usize,
    pub zone_cursor: usize,
    /// Multi-zone kits on `Panel`: show Zone Macro Card Grid instead of the active Zone's Macro Circuit.
    pub kit_grid: bool,
    pub patchbay_col: usize,
    pub patchbay_row: usize,
    pub patchbay_col_scroll: Option<usize>,
    pub patchbay_row_scroll: Option<usize>,
    pub patchbay_cable_id: Option<u16>,
    pub patchbay_zoom: f32,
    pub patchbay_v_zoom: f32,
}

impl RackUiState {
    pub(crate) fn chain_focus(&self) -> crate::RackChainFocus {
        self.chain_focus
    }

    fn select_tab(&mut self, tab: RackTab) {
        if self.tab != tab {
            self.strip_scroll = 0;
        }
        self.tab = tab;
        self.patchbay_cable_id = None;
        self.chain_focus = crate::RackChainFocus::Overview;
    }

    fn select_panel_slot(&mut self, slot: usize) {
        if self.panel_slot != slot {
            self.strip_scroll = 0;
        }
        self.panel_slot = slot;
        self.patchbay_cable_id = None;
        self.kit_grid = false;
        self.chain_focus = crate::RackChainFocus::Overview;
    }

    fn select_chain_stage(
        &mut self,
        rack: &cadence_core::mixer::Rack,
        stage: crate::RackChainFocus,
    ) -> bool {
        if !stage.belongs_to(rack) {
            return false;
        }
        self.chain_focus = stage;
        true
    }

    pub(crate) fn repair_chain_stage(&mut self, rack: &cadence_core::mixer::Rack) -> bool {
        if self.chain_focus.belongs_to(rack) {
            return false;
        }
        self.chain_focus = crate::RackChainFocus::Overview;
        true
    }

    pub(crate) fn reset_for_retarget(&mut self) {
        *self = Self {
            tab: self.tab,
            patchbay_zoom: self.patchbay_zoom,
            patchbay_v_zoom: self.patchbay_v_zoom,
            ..Self::EMPTY
        };
    }
    const EMPTY: Self = Self {
        chain_focus: crate::RackChainFocus::Overview,
        tab: RackTab::Panel,
        panel_slot: 0,
        strip_scroll: 0,
        zone_cursor: 0,
        kit_grid: false,
        patchbay_col: 0,
        patchbay_row: 0,
        patchbay_col_scroll: None,
        patchbay_row_scroll: None,
        patchbay_cable_id: None,
        patchbay_zoom: 1.0,
        patchbay_v_zoom: 1.0,
    };

    pub(crate) fn patchbay_position(&self, columns: &[Vec<u16>]) -> (usize, usize) {
        let mut col = self.patchbay_col.min(columns.len().saturating_sub(1));
        if columns.get(col).is_none_or(Vec::is_empty) {
            col = columns.iter().position(|c| !c.is_empty()).unwrap_or(0);
        }
        (
            col,
            self.patchbay_row
                .min(columns.get(col).map_or(0, Vec::len).saturating_sub(1)),
        )
    }

    pub(crate) fn focused_module(&self, zone: &RackZone) -> Option<u16> {
        match self.tab {
            RackTab::Patchbay => self.patchbay_module(zone),
            RackTab::Panel => zone
                .modules
                .get(self.panel_slot.checked_sub(1)?)
                .map(|m| m.id),
            RackTab::Zones => None,
        }
    }

    pub(crate) fn patchbay_module(&self, zone: &RackZone) -> Option<u16> {
        let columns = patchbay_columns(zone);
        let (col, row) = self.patchbay_position(&columns);
        columns[col].get(row).copied()
    }

    fn position_patchbay(&mut self, col: usize, row: usize) {
        if self.patchbay_col != col {
            self.patchbay_col_scroll = None;
        }
        if self.patchbay_row != row {
            self.patchbay_row_scroll = None;
        }
        self.patchbay_col = col;
        self.patchbay_row = row;
    }

    fn reveal_module(&mut self, zone: &RackZone, module: u16) -> bool {
        let columns = patchbay_columns(zone);
        let Some((col, row)) = super::GraphPage::locate(&columns, module) else {
            return false;
        };
        self.position_patchbay(col, row);
        self.patchbay_cable_id = None;
        true
    }

    fn repair_patchbay(&mut self, zone: &RackZone) -> Option<u16> {
        let columns = patchbay_columns(zone);
        let (col, row) = self.patchbay_position(&columns);
        self.position_patchbay(col, row);
        self.patchbay_cable_id = self
            .patchbay_cable_id
            .filter(|&id| zone.cable(id).is_some());
        columns[col].get(row).copied()
    }

    pub(crate) fn repair_voice(&mut self, patch: &RackPatch) {
        self.zone_cursor = patch.clamp_zone_index(self.zone_cursor);
        if let Some(zone) = patch.zones.get(self.zone_cursor) {
            self.panel_slot = self.panel_slot.min(zone.modules.len());
            if self.tab == RackTab::Patchbay || self.patchbay_cable_id.is_some() {
                self.repair_patchbay(zone);
            }
        } else {
            self.reset_for_retarget();
        }
    }

    fn select_zone(&mut self, patch: &RackPatch, index: usize, tab: Option<RackTab>) {
        self.zone_cursor = patch.clamp_zone_index(index);
        if let Some(tab) = tab {
            self.select_tab(tab);
        }
        self.select_panel_slot(0);
        self.position_patchbay(0, 0);
        self.repair_voice(patch);
    }

    fn strip_length(&self, patch: &RackPatch) -> usize {
        match self.tab {
            RackTab::Zones => patch.zones.len(),
            RackTab::Panel | RackTab::Patchbay => patch
                .zones
                .get(self.zone_cursor)
                .map_or(1, |zone| zone.modules.len() + 1),
        }
    }
}
impl Default for RackUiState {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// State for an explicit rack command when its lens is closed.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct DetachedRack {
    owner: Option<Id>,
    ui: RackUiState,
}

impl DetachedRack {
    fn for_rack(&self, rack: Id) -> &RackUiState {
        if self.owner == Some(rack) {
            &self.ui
        } else {
            &RackUiState::EMPTY
        }
    }
    fn for_rack_mut(&mut self, rack: Id) -> &mut RackUiState {
        if self.owner != Some(rack) {
            self.owner = Some(rack);
            self.ui = RackUiState::default();
        }
        &mut self.ui
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RackCheckpoint {
    rack: Id,
    tile: Option<TileId>,
    ui: RackUiState,
}

pub(crate) enum ZoneChoice {
    Index(usize),
    Id(u16),
    Step(isize),
}

impl Workspace {
    pub(crate) fn visible_patchbay(&self, project: &Project) -> Option<(Id, u16)> {
        let visible = self.layout.visible();
        let focus = self.layout.focus();
        std::iter::once(focus)
            .filter(|id| visible.contains(id))
            .chain(visible.iter().copied().filter(|&id| id != focus))
            .find_map(|id| {
                let deck = self.lens_at(DeckKind::Rack, Some(id))?;
                let Target::Rack(RackRef::Rack(rack)) = deck.target else {
                    return None;
                };
                let ui = &deck.state.rack;
                if ui.tab != RackTab::Patchbay {
                    return None;
                }
                let voice = project.voice_patch(rack)?;
                let zone = voice.zones.get(voice.clamp_zone_index(ui.zone_cursor))?;
                Some((rack, zone.id))
            })
    }

    pub(crate) fn select_rack_chain_stage(
        &mut self,
        project: &cadence_core::material::Project,
        rack: RackRef,
        stage: crate::RackChainFocus,
    ) -> bool {
        let Some(owner) = project.rack_ref(rack) else {
            return false;
        };
        let Some(tile) = self.layout.active_tile_id_for_kind(DeckKind::Rack) else {
            return false;
        };
        self.layout
            .deck_mut(tile)
            .filter(|deck| deck.target == Target::Rack(rack))
            .is_some_and(|deck| deck.state.rack.select_chain_stage(owner, stage))
    }

    pub(super) fn repair_rack_chain_focus(&mut self, project: &cadence_core::material::Project) {
        self.layout.repair_rack_chain_focus(project);
        if let Some(patch) = self
            .fallback_rack_ui
            .owner
            .and_then(|id| project.voice_patch(id))
        {
            self.fallback_rack_ui.ui.repair_voice(patch);
        }
    }

    /// Prefer the focused sampler, then the active zone, then another zone
    /// of the same rack. An explicit rack identity never crosses to a sibling.
    pub(crate) fn sampler_target_for_rack(
        &self,
        project: &Project,
        rack: Id,
    ) -> Option<(Id, u16, u16)> {
        let patch = project.voice_patch(rack)?;
        let ui = self.rack_ui_for_rack(rack);
        if let Some(zone) = patch.zones.get(patch.clamp_zone_index(ui.zone_cursor)) {
            let focused = ui
                .focused_module(zone)
                .and_then(|id| zone.module(id))
                .filter(|m| matches!(m.kind, ModuleKind::Sampler(_)));
            if let Some(module) = focused.or_else(|| {
                zone.modules
                    .iter()
                    .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            }) {
                return Some((rack, zone.id, module.id));
            }
        }
        patch
            .sampler_modules()
            .next()
            .map(|(zone, _, module, _)| (rack, zone, module))
    }

    fn rack_tile(&self, target: RackRef) -> Option<TileId> {
        let deck = Target::Rack(target);
        self.layout
            .active_tile_id_for_kind(DeckKind::Rack)
            .filter(|&id| self.layout.deck(id).is_some_and(|d| d.target == deck))
            .or_else(|| self.layout.find(DeckKind::Rack, deck))
    }

    pub(crate) fn rack_ui_for_target(&self, rack: RackRef) -> Option<&RackUiState> {
        Some(&self.layout.deck(self.rack_tile(rack)?)?.state.rack)
    }

    pub(crate) fn rack_ui_for_rack(&self, rack: Id) -> &RackUiState {
        self.rack_ui_for_target(RackRef::Rack(rack))
            .unwrap_or_else(|| self.fallback_rack_ui.for_rack(rack))
    }

    pub(crate) fn rack_ui(&self) -> &RackUiState {
        self.lens_at(DeckKind::Rack, None)
            .map_or(&self.fallback_rack_ui.ui, |deck| &deck.state.rack)
    }

    fn addressed_rack(&mut self, rack: Id) -> &mut RackUiState {
        if let Some(id) = self.rack_tile(RackRef::Rack(rack)) {
            if let Some(deck) = self.layout.deck_mut(id) {
                return &mut deck.state.rack;
            }
        }
        self.fallback_rack_ui.for_rack_mut(rack)
    }

    fn voice_viewport<'a>(
        &mut self,
        project: &'a Project,
        tile: Option<TileId>,
    ) -> Option<(&'a RackPatch, &mut RackUiState)> {
        let id = self.lens_id(DeckKind::Rack, tile)?;
        let deck = self.layout.deck_mut(id)?;
        let rack = match deck.target {
            Target::Rack(rack) => rack,
            Target::Song => self.subject.rack(),
            _ => return None,
        };
        let RackRef::Rack(rack) = rack else {
            return None;
        };
        Some((project.voice_patch(rack)?, &mut deck.state.rack))
    }

    pub(crate) fn rack_checkpoint(&self, rack: Id) -> RackCheckpoint {
        RackCheckpoint {
            rack,
            tile: self.rack_tile(RackRef::Rack(rack)),
            ui: *self.rack_ui_for_rack(rack),
        }
    }

    fn preview_rack(&mut self, at: RackCheckpoint) -> Option<&mut RackUiState> {
        match at.tile {
            Some(id) => self
                .layout
                .deck_mut(id)
                .filter(|deck| deck.shows(DeckKind::Rack, Target::Rack(RackRef::Rack(at.rack))))
                .map(|deck| &mut deck.state.rack),
            None => Some(self.fallback_rack_ui.for_rack_mut(at.rack)),
        }
    }

    pub(crate) fn preview_rack_patch(&mut self, at: RackCheckpoint, patch: &RackPatch) {
        if let Some(ui) = self.preview_rack(at) {
            ui.repair_voice(patch);
        }
    }

    pub(crate) fn restore_rack_preview(&mut self, at: RackCheckpoint) {
        if let Some(ui) = self.preview_rack(at) {
            *ui = at.ui;
        }
    }

    pub(crate) fn select_zone(
        &mut self,
        project: &Project,
        rack: Id,
        choice: ZoneChoice,
        tab: Option<RackTab>,
    ) -> Option<usize> {
        let patch = project.voice_patch(rack)?;
        if patch.zones.is_empty() {
            return None;
        }
        let index = match choice {
            ZoneChoice::Index(index) => patch.clamp_zone_index(index),
            ZoneChoice::Id(id) => patch.zones.iter().position(|z| z.id == id)?,
            ZoneChoice::Step(delta) => {
                let count = patch.zones.len() as isize;
                let current = patch.clamp_zone_index(self.rack_ui_for_rack(rack).zone_cursor);
                (current as isize + delta.rem_euclid(count)).rem_euclid(count) as usize
            }
        };
        self.addressed_rack(rack).select_zone(patch, index, tab);
        Some(index)
    }

    pub(crate) fn show_rack_tab(&mut self, project: &Project, tab: RackTab) {
        if let Some(id) = self.layout.active_tile_id_for_kind(DeckKind::Rack) {
            if let Some(deck) = self.layout.deck_mut(id) {
                deck.state.control_cursor = 0;
                let ui = &mut deck.state.rack;
                ui.select_tab(tab);
                if let Target::Rack(RackRef::Rack(rack)) = deck.target {
                    if let Some(patch) = project.voice_patch(rack) {
                        ui.repair_voice(patch);
                    }
                }
                return;
            }
        }
        self.fallback_rack_ui.ui.select_tab(tab);
    }

    pub(crate) fn select_panel_slot(&mut self, project: &Project, rack: Id, slot: usize) {
        let Some(patch) = project.voice_patch(rack) else {
            return;
        };
        let ui = self.addressed_rack(rack);
        let count = patch
            .zones
            .get(patch.clamp_zone_index(ui.zone_cursor))
            .map_or(0, |z| z.modules.len());
        ui.select_panel_slot(slot.min(count));
        self.reset_rack_controls(rack);
    }

    pub(crate) fn reset_rack_controls(&mut self, rack: Id) {
        if let Some(deck) = self
            .rack_tile(RackRef::Rack(rack))
            .and_then(|id| self.layout.deck_mut(id))
        {
            deck.state.control_cursor = 0;
        }
    }

    pub(crate) fn focus_panel_module<'a>(
        &mut self,
        project: &'a Project,
        rack: Id,
        module: u16,
    ) -> Option<&'a str> {
        let patch = project.voice_patch(rack)?;
        let zone = patch
            .zones
            .get(patch.clamp_zone_index(self.rack_ui_for_rack(rack).zone_cursor))?;
        let slot = zone.modules.iter().position(|m| m.id == module)? + 1;
        self.addressed_rack(rack).select_tab(RackTab::Panel);
        self.select_panel_slot(project, rack, slot);
        Some(&zone.modules[slot - 1].name)
    }

    pub(crate) fn reveal_patchbay_module(
        &mut self,
        project: &Project,
        rack: Id,
        zone_id: u16,
        module: u16,
    ) -> bool {
        let Some(patch) = project.voice_patch(rack) else {
            return false;
        };
        let Some(zone) = patch
            .zones
            .get(self.rack_ui_for_rack(rack).zone_cursor)
            .filter(|z| z.id == zone_id)
        else {
            return false;
        };
        self.addressed_rack(rack).reveal_module(zone, module)
    }

    pub(crate) fn reveal_added_module(
        &mut self,
        project: &Project,
        rack: Id,
        zone_id: u16,
        module: u16,
    ) {
        if self.reveal_patchbay_module(project, rack, zone_id, module)
            && self.rack_ui_for_rack(rack).tab == RackTab::Panel
        {
            self.focus_panel_module(project, rack, module);
        }
    }

    pub(crate) fn select_patchbay_node(
        &mut self,
        project: &Project,
        rack: Id,
        col: usize,
        row: usize,
    ) -> Option<u16> {
        let patch = project.voice_patch(rack)?;
        let ui = self.addressed_rack(rack);
        let zone = patch.zones.get(patch.clamp_zone_index(ui.zone_cursor))?;
        let module = *patchbay_columns(zone).get(col)?.get(row)?;
        ui.position_patchbay(col, row);
        ui.patchbay_cable_id = None;
        Some(module)
    }

    pub(crate) fn select_patchbay_edge(&mut self, project: &Project, rack: Id, end: bool) {
        let Some(patch) = project.voice_patch(rack) else {
            return;
        };
        let ui = self.addressed_rack(rack);
        let Some(zone) = patch.zones.get(ui.zone_cursor) else {
            return;
        };
        let cols = patchbay_columns(zone);
        let (col, _) = ui.patchbay_position(&cols);
        ui.position_patchbay(
            col,
            if end {
                cols[col].len().saturating_sub(1)
            } else {
                0
            },
        );
        ui.patchbay_cable_id = None;
    }

    pub(crate) fn select_patchbay_cable(
        &mut self,
        project: &Project,
        rack: Id,
        zone_id: u16,
        cable: u16,
    ) -> bool {
        let Some(patch) = project.voice_patch(rack) else {
            return false;
        };
        let ui = self.addressed_rack(rack);
        let Some(zone) = patch.zones.get(ui.zone_cursor).filter(|z| z.id == zone_id) else {
            return false;
        };
        if zone.cable(cable).is_none() {
            return false;
        }
        ui.patchbay_cable_id = Some(cable);
        true
    }

    pub(crate) fn reveal_cable(
        &mut self,
        project: &Project,
        rack: Id,
        zone_id: u16,
        cable: u16,
    ) -> bool {
        let Some(zone) = project.voice_patch(rack).and_then(|p| p.zone(zone_id)) else {
            return false;
        };
        let Some(source) = zone.cable(cable).map(|c| c.from_module) else {
            return false;
        };
        self.select_zone(
            project,
            rack,
            ZoneChoice::Id(zone_id),
            Some(RackTab::Patchbay),
        );
        let ui = self.addressed_rack(rack);
        ui.reveal_module(zone, source);
        ui.patchbay_cable_id = Some(cable);
        true
    }

    pub(crate) fn dismiss_patchbay_cable(&mut self) -> bool {
        let Some(deck) = self
            .layout
            .focused_mut()
            .filter(|deck| deck.kind == DeckKind::Rack)
        else {
            return false;
        };
        let ui = &mut deck.state.rack;
        ui.tab == RackTab::Patchbay && ui.patchbay_cable_id.take().is_some()
    }

    pub(crate) fn toggle_kit_grid(&mut self, project: &Project) -> Option<bool> {
        let (_, ui) = self.voice_viewport(project, None)?;
        let show = !ui.kit_grid;
        if show {
            ui.select_tab(RackTab::Panel);
            ui.select_panel_slot(0);
        }
        ui.kit_grid = show;
        Some(show)
    }

    pub(crate) fn set_rack_strip(&mut self, project: &Project, first: usize) {
        if let Some((patch, ui)) = self.voice_viewport(project, None) {
            ui.strip_scroll = first.min(ui.strip_length(patch).saturating_sub(1));
        }
    }

    pub(crate) fn pan_rack(
        &mut self,
        project: &Project,
        tile: Option<TileId>,
        dx: isize,
        dy: isize,
    ) {
        let Some((patch, ui)) = self.voice_viewport(project, tile) else {
            return;
        };
        if ui.tab == RackTab::Patchbay {
            let Some(zone) = patch.zones.get(patch.clamp_zone_index(ui.zone_cursor)) else {
                return;
            };
            let cols = patchbay_columns(zone);
            if dx != 0 {
                ui.patchbay_col_scroll = Some(
                    ui.patchbay_col_scroll
                        .unwrap_or(ui.patchbay_col)
                        .saturating_add_signed(dx)
                        .min(cols.len() - 1),
                );
            }
            if dy != 0 {
                let rows = cols.iter().map(Vec::len).max().unwrap_or(0);
                ui.patchbay_row_scroll = Some(
                    ui.patchbay_row_scroll
                        .unwrap_or(ui.patchbay_row)
                        .saturating_add_signed(dy)
                        .min(rows.saturating_sub(1)),
                );
            }
        } else {
            let delta = if dx != 0 { dx } else { dy };
            ui.strip_scroll = ui
                .strip_scroll
                .saturating_add_signed(delta)
                .min(ui.strip_length(patch).saturating_sub(1));
        }
    }

    pub(super) fn zoom_patchbay(
        &mut self,
        project: &Project,
        tile: Option<TileId>,
        change: Zoom,
    ) -> Option<f32> {
        let (_, ui) = self
            .voice_viewport(project, tile)
            .filter(|(_, ui)| ui.tab == RackTab::Patchbay)?;
        match change {
            Zoom::Fit | Zoom::Reset => {
                ui.patchbay_zoom = 1.0;
                ui.patchbay_v_zoom = 1.0;
                ui.patchbay_col_scroll = None;
                ui.patchbay_row_scroll = None;
            }
            Zoom::In | Zoom::Out | Zoom::Scale(..) => {
                ui.patchbay_zoom = state::scaled_zoom(
                    ui.patchbay_zoom,
                    change.factor(WHEEL_ZOOM_BASE_FACTOR),
                    state::GRAPH_ZOOM_MIN,
                    state::GRAPH_ZOOM_MAX,
                )
            }
        }
        Some(ui.patchbay_zoom)
    }

    pub(super) fn zoom_patchbay_vertical(
        &mut self,
        project: &Project,
        tile: Option<TileId>,
        factor: f32,
    ) -> Option<f32> {
        let (_, ui) = self
            .voice_viewport(project, tile)
            .filter(|(_, ui)| ui.tab == RackTab::Patchbay)?;
        ui.patchbay_v_zoom = state::scaled_zoom(
            ui.patchbay_v_zoom,
            factor,
            state::GRAPH_V_ZOOM_MIN,
            state::GRAPH_V_ZOOM_MAX,
        );
        Some(ui.patchbay_v_zoom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::SplitAxis;
    use crate::pointer::SoundOp;
    use crate::view::{AudioSnapshot, DeckView};
    use crate::{Action, App, EntityRef, ParamRef};

    #[test]
    fn a_missing_zone_cannot_delete_the_current_selection() {
        let mut app = App::new_in_memory(Project::demo(), "zone.json".into()).unwrap();
        let rack = app.selected_voice_rack_id().unwrap();
        app.open_rack(RackRef::Rack(rack)).unwrap();
        app.apply(Action::ZoneDuplicate {
            rack: Some(rack),
            name: Some("Spare".into()),
        })
        .unwrap();
        let before = app.revision();
        let selected = *app.rack_ui();
        let missing = app.doc.zone_ids(rack).unwrap().allocate().unwrap();
        assert!(app
            .request_delete_entity(EntityRef::Zone {
                rack,
                zone: missing
            })
            .is_err());
        assert_eq!(app.revision(), before);
        assert_eq!(app.rack_ui(), &selected);
    }

    #[test]
    fn same_rack_twins_project_controls_for_their_own_zone() {
        let mut app = App::new_in_memory(Project::demo(), "twins.json".into()).unwrap();
        let rack = app.selected_voice_rack_id().unwrap();
        app.open_rack(RackRef::Rack(rack)).unwrap();
        app.apply(Action::ZoneDuplicate {
            rack: Some(rack),
            name: Some("Spare".into()),
        })
        .unwrap();
        let first = app.layout().focus();
        app.set_rack_tab(RackTab::Zones);
        app.apply_pointer_op(SoundOp::SelectRackZone(0)).unwrap();
        app.toggle_tile_pin(first).unwrap();
        app.split_tile(first, SplitAxis::Vertical, Some(DeckKind::Rack))
            .unwrap();
        let second = app.layout().focus();
        app.set_rack_tab(RackTab::Zones);
        app.apply_pointer_op(SoundOp::SelectRackZone(1)).unwrap();
        let frame = app.frame_view(&AudioSnapshot::default(), "");
        for (tile, index) in [(first, 0), (second, 1)] {
            let DeckView::Rack(view) = &frame.decks.iter().find(|d| d.id == tile).unwrap().view
            else {
                panic!("Expected Sound Rack")
            };
            let address_zone = view
                .controls
                .iter()
                .find_map(|control| match control.address {
                    Some(ParamRef::Zone { zone, .. }) => Some(zone),
                    _ => None,
                });
            assert_eq!(
                address_zone,
                Some(app.voice_patch(rack).unwrap().zones[index].id)
            );
        }
    }

    #[test]
    fn editing_another_rack_keeps_a_pinned_patchbay_and_cable() {
        let mut app = App::new_in_memory(Project::demo(), "rack.json".into()).unwrap();
        let rack = app.project().voice_racks().next().unwrap().id;
        let other = app.project().voice_racks().nth(1).unwrap().id;
        app.open_rack(RackRef::Rack(rack)).unwrap();
        app.set_rack_tab(RackTab::Patchbay);
        let cable = app.voice_patch(rack).unwrap().zones[0].cables[0].id;
        app.apply_pointer_op(SoundOp::SelectRackCable(cable))
            .unwrap();
        app.toggle_tile_pin(app.layout().focus()).unwrap();
        let before = *app.rack_ui();
        assert_eq!(before.patchbay_cable_id, Some(cable));
        app.apply(Action::ZoneDuplicate {
            rack: Some(other),
            name: Some("Spare".into()),
        })
        .unwrap();
        assert_eq!(app.rack_ui(), &before);
        assert_eq!(app.rack_ui_for(other).zone_cursor, 1);
    }
}
