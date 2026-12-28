//! The same strip order and row list drive selection, panning and frame projection.
use super::{zoom::ListZoomChange, DeckKind, ListZoom, Target, TileId, Workspace};
use crate::layout::Tile;
use crate::view::{mixer_bank_scroll_window, mixer_detail_scroll_window, MixerCapacity};
use crate::{ControlTarget, Id, MixerSlot, OutParam, ParamRef, Project, RackRef, RackRole};

pub(crate) fn racks(project: &Project) -> Vec<RackRef> {
    let mut out = Vec::with_capacity(project.racks.len() + 1);
    for role in [RackRole::Voice, RackRole::Bus, RackRole::Return] {
        out.extend(
            project
                .racks
                .iter()
                .filter(|r| r.role() == role)
                .map(|r| RackRef::Rack(r.id)),
        );
    }
    out.push(RackRef::Master);
    out
}

/// Explicit sends precede the implicit zero-amount sends referenced by controllers.
pub(crate) fn send_targets(project: &Project, id: Id) -> Vec<(Id, Option<f32>)> {
    let Some(rack) = project.rack(id).filter(|r| r.role().can_send()) else {
        return Vec::new();
    };
    let mut sends: Vec<_> = rack
        .out
        .sends
        .iter()
        .map(|s| (s.target, Some(s.amount)))
        .collect();
    let macros = project
        .macros
        .iter()
        .flat_map(|m| m.bindings.iter().map(|b| b.target));
    let curves = project.modulations.iter().map(|m| m.target);
    for address in macros.chain(curves) {
        let ParamRef::Send { rack, target } = address else {
            continue;
        };
        if rack == RackRef::Rack(id)
            && !sends.iter().any(|&(existing, _)| existing == target)
            && project
                .rack(target)
                .is_some_and(|r| r.role() == RackRole::Return)
        {
            sends.push((target, None));
        }
    }
    sends
}

fn details(project: &Project, rack: RackRef) -> Vec<MixerSlot> {
    let mut rows: Vec<_> = project
        .rack_chain(rack)
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(i, _)| MixerSlot::Insert(i))
        .collect();
    if let RackRef::Rack(id) = rack {
        rows.extend((0..send_targets(project, id).len()).map(MixerSlot::Send));
        if project
            .rack(id)
            .is_some_and(|r| r.role().can_route_to_bus())
        {
            rows.push(MixerSlot::Output);
        }
    }
    let count = project.ducks.iter().filter(|d| d.target == rack).count();
    rows.extend((0..count).map(MixerSlot::Duck));
    rows
}

pub(crate) fn slots(project: &Project, rack: RackRef) -> Vec<MixerSlot> {
    let mut rows = details(project, rack);
    rows.extend([MixerSlot::Fader, MixerSlot::Pan]);
    rows
}

/// The control a strip shows at `slot`. A slot is a position. The control names the
/// insert, send or duck there, as the same row does in the rack's own channel.
pub(crate) fn control(project: &Project, rack: RackRef, slot: MixerSlot) -> Option<ControlTarget> {
    project.rack_ref(rack)?;
    Some(match slot {
        MixerSlot::Fader => ControlTarget::Param(ParamRef::Out {
            rack,
            param: OutParam::Gain,
        }),
        MixerSlot::Pan => ControlTarget::Param(ParamRef::Out {
            rack,
            param: OutParam::Pan,
        }),
        MixerSlot::Insert(index) => ControlTarget::Effect(project.rack_chain(rack)?.get(index)?.id),
        MixerSlot::Send(index) => {
            let &(target, _) = send_targets(project, rack.id()?).get(index)?;
            ControlTarget::Param(ParamRef::Send { rack, target })
        }
        MixerSlot::Output => ControlTarget::RackOutput(rack.id()?),
        MixerSlot::Duck(index) => {
            let mut ducks = project.ducks.iter().filter(|duck| duck.target == rack);
            ControlTarget::DuckDepth(ducks.nth(index)?.id)
        }
    })
}

fn resolve_slot(wanted: MixerSlot, rows: &[MixerSlot]) -> MixerSlot {
    match wanted {
        MixerSlot::Fader | MixerSlot::Pan => wanted,
        _ if rows.contains(&wanted) => wanted,
        MixerSlot::Insert(_) | MixerSlot::Duck(_) | MixerSlot::Send(_) | MixerSlot::Output => rows
            .iter()
            .rev()
            .copied()
            .find(|slot| std::mem::discriminant(slot) == std::mem::discriminant(&wanted))
            .unwrap_or_default(),
    }
}

/// One Mixer tile's local cursor and scroll windows. The strip itself is the
/// tile's rack target when pinned, and the workspace subject when following.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerUiState {
    zoom: ListZoom,
    slot: MixerSlot,
    capacity: MixerCapacity,
    bank_scroll: usize,
    detail_scroll: usize,
    bank_follow: bool,
    detail_follow: bool,
    hovered_chip_scroll: Option<(RackRef, usize)>,
    detail_rack: Option<RackRef>,
}

impl Default for MixerUiState {
    fn default() -> Self {
        Self {
            zoom: ListZoom::default(),
            slot: MixerSlot::default(),
            capacity: MixerCapacity::new(4, 3, true),
            bank_scroll: 0,
            detail_scroll: 0,
            bank_follow: true,
            detail_follow: true,
            hovered_chip_scroll: None,
            detail_rack: None,
        }
    }
}

impl MixerUiState {
    pub fn zoom(&self) -> ListZoom {
        self.zoom
    }

    pub fn slot(&self) -> MixerSlot {
        self.slot
    }
    pub fn page_size(&self) -> usize {
        self.capacity.strips
    }
    pub fn detail_rows(&self) -> usize {
        self.capacity.detail_rows
    }
    pub fn bank_scroll(&self) -> usize {
        self.bank_scroll
    }
    pub fn detail_scroll(&self) -> usize {
        self.detail_scroll
    }
    pub(crate) fn bank_follow(&self) -> bool {
        self.bank_follow
    }
    pub(crate) fn detail_follow(&self) -> bool {
        self.detail_follow
    }
    pub(crate) fn hovered_chip_scroll(&self) -> Option<(RackRef, usize)> {
        self.hovered_chip_scroll
    }

    fn resolved(mut self, project: &Project, rack: RackRef, selected_index: usize) -> Self {
        if self.detail_rack != Some(rack) {
            self.detail_rack = Some(rack);
            self.bank_follow = true;
            self.detail_follow = true;
            self.detail_scroll = 0;
            self.hovered_chip_scroll = None;
        }
        let bank_len = self.capacity.bank_len(project);
        let bank = (self.bank_follow && selected_index < bank_len).then_some(selected_index);
        self.bank_scroll =
            mixer_bank_scroll_window(bank, bank_len, self.capacity.strips, self.bank_scroll);
        let rows = details(project, rack);
        self.slot = resolve_slot(self.slot, &rows);
        let focused = if self.detail_follow {
            rows.iter().position(|&r| r == self.slot)
        } else {
            None
        };
        self.detail_scroll = mixer_detail_scroll_window(
            focused,
            rows.len(),
            self.capacity.detail_rows,
            self.detail_scroll,
        );
        self
    }

    fn pan(&mut self, project: &Project, hovered: Option<RackRef>, dx: isize, dy: isize) {
        let pan = |current: usize, delta: isize, limit: usize| {
            current.min(limit).saturating_add_signed(delta).min(limit)
        };
        if dx != 0 && !project.racks.is_empty() {
            let limit = self
                .capacity
                .bank_len(project)
                .saturating_sub(self.capacity.strips);
            self.bank_follow = false;
            self.bank_scroll = pan(self.bank_scroll, dx, limit);
        }
        if dy == 0 || self.capacity.detail_rows == 0 {
            return;
        }
        let Some(target) = hovered
            .or(self.detail_rack)
            .filter(|&r| project.rack_ref(r).is_some())
        else {
            return;
        };
        let limit = details(project, target)
            .len()
            .saturating_sub(self.capacity.detail_rows);
        if Some(target) == self.detail_rack {
            self.detail_follow = false;
            self.detail_scroll = pan(self.detail_scroll, dy, limit);
        } else {
            let previous = self
                .hovered_chip_scroll
                .filter(|&(rack, _)| rack == target)
                .map_or(0, |(_, row)| row);
            self.hovered_chip_scroll = Some((target, pan(previous, dy, limit)));
        }
    }
}

fn strip(tile: &Tile, shared: RackRef) -> RackRef {
    match tile.deck.target {
        Target::Rack(rack) if tile.pinned => rack,
        _ => shared,
    }
}

fn window(
    tile: &Tile,
    shared: RackRef,
    project: &Project,
    all: &[RackRef],
) -> (usize, MixerUiState) {
    let rack = strip(tile, shared);
    let index = all
        .iter()
        .position(|&r| r == rack)
        .or_else(|| all.iter().position(|&r| r == shared))
        .unwrap_or(0);
    (
        index,
        tile.deck.state.mixer.resolved(project, all[index], index),
    )
}

impl Workspace {
    pub(crate) fn mixer(&self) -> &MixerUiState {
        self.lens_at(DeckKind::Mixer, None)
            .map_or(&self.fallback_mixer, |d| &d.state.mixer)
    }

    fn mixer_mut(&mut self) -> &mut MixerUiState {
        self.layout
            .active_tile_id_for_kind(DeckKind::Mixer)
            .and_then(|id| self.layout.deck_mut(id))
            .map_or(&mut self.fallback_mixer, |deck| &mut deck.state.mixer)
    }

    pub(super) fn zoom_mixer(
        &mut self,
        tile: Option<TileId>,
        change: ListZoomChange,
    ) -> Option<f32> {
        let id = self.lens_id(DeckKind::Mixer, tile)?;
        let state = &mut self.layout.deck_mut(id)?.state.mixer;
        if matches!(change, ListZoomChange::Horizontal(super::zoom::Zoom::Fit)) {
            state.bank_scroll = 0;
            state.detail_scroll = 0;
            state.hovered_chip_scroll = None;
        }
        Some(state.zoom.apply(change))
    }

    pub(crate) fn update_mixer_viewport(&mut self, tile: TileId, capacity: MixerCapacity) {
        if let Some(deck) = self
            .layout
            .deck_mut(tile)
            .filter(|d| d.kind == DeckKind::Mixer)
        {
            deck.state.mixer.capacity = capacity;
        }
    }

    pub(super) fn focused_mixer_strip(&self) -> Option<RackRef> {
        let tile = self
            .layout
            .focused_tile()
            .filter(|t| t.deck.kind == DeckKind::Mixer)?;
        Some(strip(tile, self.subject.rack()))
    }

    /// Only explicit strip navigation can retarget a pinned Mixer.
    pub(crate) fn select_mixer_strip(&mut self, project: &Project, rack: RackRef) -> bool {
        if project.rack_ref(rack).is_none() {
            return false;
        }
        if let Some(deck) = self
            .layout
            .focused_mut()
            .filter(|d| d.kind == DeckKind::Mixer)
        {
            deck.target = Target::Rack(rack);
        }
        self.select_rack(rack);
        self.repair_mixer_slot(project);
        true
    }

    pub(crate) fn select_mixer_slot(&mut self, project: &Project, slot: MixerSlot) {
        let state = self.mixer_mut();
        state.slot = slot;
        state.detail_follow = true;
        self.repair_mixer_slot(project);
    }

    pub(crate) fn repair_mixer_slot(&mut self, project: &Project) {
        let rack = self
            .layout
            .active_tile_id_for_kind(DeckKind::Mixer)
            .and_then(|id| self.layout.tile(id))
            .map_or(self.subject.rack(), |tile| strip(tile, self.subject.rack()));
        let state = self.mixer_mut();
        state.slot = resolve_slot(state.slot, &details(project, rack));
    }

    pub(crate) fn mixer_window(
        &self,
        tile: &Tile,
        project: &Project,
        all: &[RackRef],
    ) -> (usize, MixerUiState) {
        window(tile, self.subject.rack(), project, all)
    }

    pub(crate) fn sync_mixer(&mut self, project: &Project) {
        if self.layout.find_kind(DeckKind::Mixer).is_none() {
            return;
        }
        let shared = self.subject.rack();
        let all = racks(project);
        self.layout.sync_mixers(|tile| {
            let (index, state) = window(tile, shared, project, &all);
            (all[index], state)
        });
    }

    pub(crate) fn hovered_mixer_rack(&self, id: TileId) -> Option<RackRef> {
        let hover = self.hovered_context()?;
        if self.lens_id(DeckKind::Mixer, hover.tile) != Some(id) {
            return None;
        }
        match hover.entity {
            Some(crate::pointer::HoveredEntity::Lens(hit)) => hit.mixer().map(|(rack, _)| rack),
            _ => None,
        }
    }

    pub(crate) fn pan_mixer(
        &mut self,
        project: &Project,
        tile: Option<TileId>,
        dx: isize,
        dy: isize,
    ) {
        let Some(id) = self.lens_id(DeckKind::Mixer, tile) else {
            return;
        };
        let hovered = self.hovered_mixer_rack(id);
        if let Some(tile) = self.layout.tile_mut(id) {
            let (_, mut state) = window(tile, self.subject.rack(), project, &racks(project));
            state.pan(project, hovered, dx, dy);
            tile.deck.state.mixer = state;
        }
    }
}
