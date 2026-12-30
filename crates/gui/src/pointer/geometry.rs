//! Hit-target cursor hints and deck/control coordinate resolution.
use super::*;
use crate::decks::pattern::pattern_step_width;

pub(super) fn should_highlight_hover(target: HitTarget) -> bool {
    !matches!(
        target,
        HitTarget::Chrome(ChromeHit::TileHeader(_) | ChromeHit::DeckBody { .. })
            | HitTarget::Arrange(ArrangeHit::TimelineBody | ArrangeHit::LaneTimelineRow { .. })
            | HitTarget::Pattern(PatternHit::PianoRollBody)
            | HitTarget::Sample(SampleHit::WaveformCanvas | SampleHit::MinimapCanvas)
            | HitTarget::Bank(BankHit::SectionsPane | BankHit::LaunchPane | BankHit::MaterialPane)
            | HitTarget::Graph(GraphHit::Canvas)
            | HitTarget::Overlay(OverlayHit::Backdrop | OverlayHit::Card)
            | HitTarget::Radial(RadialHit::Backdrop | RadialHit::Crown | RadialHit::CenterCancel)
    )
}

pub(super) fn cursor_for_target(target: HitTarget, frame: &FrameView) -> PointerCursorKind {
    match target {
        HitTarget::Chrome(h) => match h {
            ChromeHit::SoundRack { .. }
            | ChromeHit::PlayToggle
            | ChromeHit::ModeToggle
            | ChromeHit::ClipClear
            | ChromeHit::FollowToggle
            | ChromeHit::SongPropsOpen
            | ChromeHit::FileHubOpen
            | ChromeHit::PaletteOpen
            | ChromeHit::HelpOpen
            | ChromeHit::AudioDevices
            | ChromeHit::AddTile
            | ChromeHit::MacroBadge
            | ChromeHit::RecordBadge(_)
            | ChromeHit::AuditionBadge
            | ChromeHit::TrailCrumb(_)
            | ChromeHit::TileLensButton(_)
            | ChromeHit::TilePinButton(_)
            | ChromeHit::TileZoomButton(_)
            | ChromeHit::TileSplitButton(_)
            | ChromeHit::TileCloseButton(_) => PointerCursorKind::Pointer,
            ChromeHit::SplitGutter {
                axis: SplitAxis::Horizontal,
                ..
            } => PointerCursorKind::EwResize,
            ChromeHit::SplitGutter {
                axis: SplitAxis::Vertical,
                ..
            } => PointerCursorKind::NsResize,
            ChromeHit::TileHeader(_) => PointerCursorKind::Grab,
            ChromeHit::DeckBody { .. } => PointerCursorKind::Default,
        },
        HitTarget::Arrange(h) => match h {
            ArrangeHit::Ruler
            | ArrangeHit::SectionBand { .. }
            | ArrangeHit::LaneHeader { .. }
            | ArrangeHit::LaneMute { .. }
            | ArrangeHit::LaneSolo { .. }
            | ArrangeHit::AddLaneButton
            | ArrangeHit::FormToggle(_)
            | ArrangeHit::FormSectionCard { .. }
            | ArrangeHit::AddSectionButton
            | ArrangeHit::CompareToggle
            | ArrangeHit::InlineTab(_)
            | ArrangeHit::InlinePlacementPhase { .. }
            | ArrangeHit::InlinePlacementOwn { .. }
            | ArrangeHit::InlinePlacementReplace { .. }
            | ArrangeHit::InlinePlacementLocal { .. }
            | ArrangeHit::InlinePlacementOpenRack { .. }
            | ArrangeHit::InlineSectionLoop { .. }
            | ArrangeHit::InlineSectionDup { .. }
            | ArrangeHit::InlineSectionEdit { .. }
            | ArrangeHit::InlineOpenOrbit { .. }
            | ArrangeHit::InlineLaneReplaceRack { .. }
            | ArrangeHit::InlineLaneTranspose { .. } => PointerCursorKind::Pointer,
            ArrangeHit::Placement { .. } => PointerCursorKind::Grab,
            ArrangeHit::PlacementResizeRight { .. } => PointerCursorKind::EwResize,
            ArrangeHit::TimelineBody | ArrangeHit::LaneTimelineRow { .. } => {
                PointerCursorKind::Default
            }
        },
        HitTarget::Pattern(h) => match h {
            PatternHit::StepRuler
            | PatternHit::NoteBar { .. }
            | PatternHit::RhythmPad { .. }
            | PatternHit::SourceChip { .. }
            | PatternHit::MaterialTab { .. }
            | PatternHit::StageChip { .. }
            | PatternHit::StageBypass { .. }
            | PatternHit::StageMonitorPin { .. }
            | PatternHit::AddStage { .. }
            | PatternHit::SideInput { .. }
            | PatternHit::SideInputSwap { .. }
            | PatternHit::EditScope { .. }
            | PatternHit::ForkCopy { .. }
            | PatternHit::ClearScopeOverride { .. }
            | PatternHit::UsesBadge { .. }
            | PatternHit::TraceToggle { .. }
            | PatternHit::TraceStep { .. }
            | PatternHit::MonitorHeader { .. }
            | PatternHit::MonitorUnpin { .. }
            | PatternHit::PatchbayNode { .. }
            | PatternHit::PatchbaySidePort { .. }
            | PatternHit::NewMaterialButton { .. }
            | PatternHit::BranchButton { .. }
            | PatternHit::TransformBypass { .. }
            | PatternHit::TransformModeCycle { .. }
            | PatternHit::ComposeToggle
            | PatternHit::GhostsToggle
            | PatternHit::ComposePetal(_)
            | PatternHit::TupletOption(_) => PointerCursorKind::Pointer,
            PatternHit::TupletBackdrop => PointerCursorKind::Default,
            PatternHit::NoteResizeRight { .. } => PointerCursorKind::EwResize,
            PatternHit::VelocityStem { .. }
            | PatternHit::ValuePoint { .. }
            | PatternHit::TransformDial { .. } => PointerCursorKind::NsResize,
            PatternHit::ValueCanvas => PointerCursorKind::Crosshair,
            PatternHit::PianoRollBody => PointerCursorKind::Default,
        },
        HitTarget::Rack(h) => match h {
            RackHit::Tab(_)
            | RackHit::ModulePill(_)
            | RackHit::BrowseModule(_)
            | RackHit::ModuleBypass(_)
            | RackHit::ZonePill(_)
            | RackHit::ZoneMute(_)
            | RackHit::ZoneSolo(_)
            | RackHit::ToggleKitGrid
            | RackHit::KitZoneCard(_)
            | RackHit::ChainOverview
            | RackHit::ChainOut
            | RackHit::ChainEffect(_)
            | RackHit::ChainEffectBypass(_)
            | RackHit::AddChainEffect
            | RackHit::ModulatorPill(_)
            | RackHit::ModulatorBypass(_)
            | RackHit::ModulatorTriggerLane(_)
            | RackHit::AddModulator
            | RackHit::AddModLink(_)
            | RackHit::RemoveModLink(_)
            | RackHit::OpenSampleDeck { .. }
            | RackHit::ScrollQuickStrip { .. }
            | RackHit::ZoneBlock { .. }
            | RackHit::PatchbayNode { .. }
            | RackHit::PatchbayCable { .. } => PointerCursorKind::Pointer,
            RackHit::ParamDial(addr) => {
                if addr.is_discrete() {
                    PointerCursorKind::Pointer
                } else {
                    PointerCursorKind::NsResize
                }
            }
            RackHit::PatchbayPort { .. }
            | RackHit::FilterHandle { .. }
            | RackHit::EnvPoint { .. } => PointerCursorKind::Crosshair,
            RackHit::ControlRow(_) => {
                if find_control_view(target, frame).is_some_and(control_view_is_draggable) {
                    PointerCursorKind::NsResize
                } else {
                    PointerCursorKind::Pointer
                }
            }
        },
        HitTarget::Effect(h) => match h {
            EffectHit::FilterCutoffHandle
            | EffectHit::EqBandHandle(_)
            | EffectHit::DynamicsThresholdHandle
            | EffectHit::DriveHandle => PointerCursorKind::Crosshair,
            EffectHit::BypassToggle => PointerCursorKind::Pointer,
            EffectHit::ControlRow(row) => {
                let _ = row;
                if find_control_view(target, frame).is_some_and(control_view_is_draggable) {
                    PointerCursorKind::NsResize
                } else {
                    PointerCursorKind::Pointer
                }
            }
        },
        HitTarget::Mixer(h) => match h {
            MixerHit::Strip(_) | MixerHit::Mute(_) | MixerHit::Solo(_) => {
                PointerCursorKind::Pointer
            }
            MixerHit::DetailRow {
                slot: MixerSlot::Send(_),
                ..
            } => PointerCursorKind::EwResize,
            MixerHit::DetailRow { .. } => PointerCursorKind::Pointer,
            MixerHit::Fader(_) => PointerCursorKind::NsResize,
            MixerHit::Pan(_) => PointerCursorKind::EwResize,
        },
        HitTarget::Sample(h) => match h {
            SampleHit::WaveformCanvas => PointerCursorKind::Crosshair,
            SampleHit::MinimapCanvas
            | SampleHit::Browse
            | SampleHit::ToggleLoop
            | SampleHit::ToggleSnapZero
            | SampleHit::RiffSyncButton
            | SampleHit::WavEditButton
            | SampleHit::SliceActionButton => PointerCursorKind::Pointer,
            SampleHit::ToolbarField(_) => PointerCursorKind::NsResize,
            SampleHit::SliceFlag(_)
            | SampleHit::CropStart
            | SampleHit::CropEnd
            | SampleHit::LoopStart
            | SampleHit::LoopEnd => PointerCursorKind::EwResize,
        },
        HitTarget::Bank(h) => match h {
            BankHit::SectionsPane | BankHit::LaunchPane | BankHit::MaterialPane => {
                PointerCursorKind::Default
            }
            BankHit::SectionPill(_)
            | BankHit::LaunchSlot { .. }
            | BankHit::MaterialRow(_)
            | BankHit::EmptyCreate { .. } => PointerCursorKind::Pointer,
        },
        HitTarget::Graph(h) => match h {
            GraphHit::Canvas => PointerCursorKind::Default,
            GraphHit::SignalNode { .. }
            | GraphHit::SignalCable(_)
            | GraphHit::CompNode { .. }
            | GraphHit::ModeToggle(_) => PointerCursorKind::Pointer,
        },
        HitTarget::Macros(h) => match h {
            MacroHit::Dial(_) => PointerCursorKind::NsResize,
            MacroHit::AssignHandle(_) => PointerCursorKind::Grab,
            MacroHit::ScrollStrip { .. } | MacroHit::BindingRow { .. } => {
                PointerCursorKind::Pointer
            }
        },
        HitTarget::Devices(_) | HitTarget::Take(_) => PointerCursorKind::Pointer,
        HitTarget::Orbit(h) => match h {
            OrbitHit::PhaseHandle { .. } => PointerCursorKind::Grab,
            OrbitHit::PartPill { .. } => PointerCursorKind::Pointer,
        },
        HitTarget::Overlay(h) => match h {
            OverlayHit::Backdrop | OverlayHit::Card => PointerCursorKind::Default,
            OverlayHit::Tab(_)
            | OverlayHit::Search
            | OverlayHit::Row(_)
            | OverlayHit::FieldRow(_)
            | OverlayHit::BrowserAction(_)
            | OverlayHit::JamKey(_)
            | OverlayHit::LaunchPart(_)
            | OverlayHit::ActionButton(_) => PointerCursorKind::Pointer,
        },
        HitTarget::Radial(h) => match h {
            RadialHit::Backdrop | RadialHit::CenterCancel => PointerCursorKind::Default,
            RadialHit::CenterBack => PointerCursorKind::Pointer,
            RadialHit::Crown => {
                if matches!(
                    frame.overlay.as_ref(),
                    Some(OverlayView::Radial(r)) if r.can_go_back && r.value_input_text.is_none()
                ) {
                    PointerCursorKind::Pointer
                } else {
                    PointerCursorKind::Default
                }
            }
            RadialHit::Petal(idx) => match frame.overlay.as_ref() {
                Some(OverlayView::Radial(r)) => match r.petals.get(idx).map(|p| &p.kind) {
                    Some(RadialPetalKindView::Sculpt {
                        disabled: false, ..
                    }) => PointerCursorKind::EwResize,
                    _ => PointerCursorKind::Pointer,
                },
                _ => PointerCursorKind::Pointer,
            },
        },
    }
}

pub(super) fn deck_kind_for_target(target: HitTarget) -> Option<DeckKind> {
    match target {
        HitTarget::Chrome(ChromeHit::DeckBody { kind, .. }) => Some(kind),
        HitTarget::Arrange(_) => Some(DeckKind::Arrange),
        HitTarget::Pattern(_) => Some(DeckKind::Pattern),
        HitTarget::Orbit(_) => Some(DeckKind::Orbit),
        HitTarget::Rack(_) => Some(DeckKind::Rack),
        HitTarget::Effect(_) => Some(DeckKind::Effect),
        HitTarget::Mixer(_) => Some(DeckKind::Mixer),
        HitTarget::Sample(_) => Some(DeckKind::Sample),
        HitTarget::Bank(_) => Some(DeckKind::Bank),
        HitTarget::Graph(_) => Some(DeckKind::Graph),
        HitTarget::Macros(_) => Some(DeckKind::Macros),
        HitTarget::Devices(_) => Some(DeckKind::Midi),
        HitTarget::Take(_) => Some(DeckKind::Take),
        HitTarget::Chrome(_) | HitTarget::Overlay(_) | HitTarget::Radial(_) => None,
    }
}

/// Limit target lookup to visible anchors in the given deck. Identical
/// controls in pinned siblings can share every identifier except the tile.
pub(super) fn tile_hits(
    hits: &HitMap,
    tile: TileId,
    kind: DeckKind,
) -> impl Iterator<Item = &crate::hit::HitEntry> {
    let body = hits.find_target(HitTarget::Chrome(ChromeHit::DeckBody { tile, kind }));
    hits.entries().iter().filter(move |entry| {
        let [x, y] = entry.shape.anchor_point();
        body.is_some_and(|area| area.contains(x, y)) && HitShape::Rect(entry.clip).contains(x, y)
    })
}

pub(super) fn resolve_tile_at(
    x: f32,
    y: f32,
    target: HitTarget,
    frame: &FrameView,
    hits: &HitMap,
) -> Option<TileId> {
    let expected = deck_kind_for_target(target);
    for entry in hits.hit_test_all(x, y) {
        if let HitTarget::Chrome(
            ChromeHit::DeckBody { tile, .. }
            | ChromeHit::TileHeader(tile)
            | ChromeHit::TileLensButton(tile)
            | ChromeHit::TilePinButton(tile)
            | ChromeHit::TileZoomButton(tile)
            | ChromeHit::TileSplitButton(tile)
            | ChromeHit::TileCloseButton(tile),
        ) = entry.target
        {
            let slot = frame.decks.iter().find(|d| d.id == tile)?;
            return expected
                .is_none_or(|kind| kind == slot.kind)
                .then_some(tile);
        }
    }
    None
}

fn deck_at(x: f32, y: f32, frame: &FrameView, hits: &HitMap) -> Option<DeckKind> {
    for entry in hits.hit_test_all(x, y) {
        if let Some(kind) = deck_kind_for_target(entry.target) {
            return Some(kind);
        }
        if let HitTarget::Chrome(
            ChromeHit::TileHeader(tile)
            | ChromeHit::TileLensButton(tile)
            | ChromeHit::TilePinButton(tile)
            | ChromeHit::TileZoomButton(tile)
            | ChromeHit::TileSplitButton(tile)
            | ChromeHit::TileCloseButton(tile),
        ) = entry.target
        {
            if let Some(slot) = frame.decks.iter().find(|d| d.id == tile) {
                return Some(slot.kind);
            }
        }
    }
    None
}

pub(super) fn resolve_deck_at(x: f32, y: f32, frame: &FrameView, hits: &HitMap) -> DeckKind {
    deck_at(x, y, frame, hits).unwrap_or_else(|| {
        frame
            .decks
            .iter()
            .find(|d| d.focused)
            .map_or(DeckKind::Arrange, |d| d.kind)
    })
}

/// A hit in a specific tile can only resolve against that tile.
/// Keyboard and uncaptured gestures use the focused lens or the first visible match.
fn view_for_tile<T>(
    frame: &FrameView,
    tile: Option<TileId>,
    extract: impl Fn(&DeckView) -> Option<&T>,
) -> Option<&T> {
    if let Some(tile) = tile {
        return extract(&frame.decks.iter().find(|d| d.id == tile)?.view);
    }
    frame
        .decks
        .iter()
        .find(|d| d.focused)
        .and_then(|d| extract(&d.view))
        .or_else(|| frame.decks.iter().find_map(|d| extract(&d.view)))
}

/// Resolve both Orbit affordances against the ring in the hit tile. An
/// identical placement ID may be visible at a different visit in a sibling.
pub(super) fn orbit_occurrence_at(
    frame: &FrameView,
    tile: Option<TileId>,
    hit: OrbitHit,
) -> Option<cadence_app::layout::MaterialOccurrence> {
    let placement = match hit {
        OrbitHit::PhaseHandle { placement_id, .. } | OrbitHit::PartPill { placement_id, .. } => {
            placement_id
        }
    };
    view_for_tile(frame, tile, |view| match view {
        DeckView::Orbit(orbit) => Some(orbit.as_ref()),
        _ => None,
    })?
    .rings
    .iter()
    .find(|ring| ring.placement_id == placement)
    .map(|ring| ring.occurrence())
}

pub(super) fn pattern_slot_zoom_scroll(frame: &FrameView, tile: Option<TileId>) -> (f32, isize) {
    tile.and_then(|id| frame.decks.iter().find(|d| d.id == id))
        .or_else(|| {
            frame
                .decks
                .iter()
                .find(|d| d.focused && d.kind == DeckKind::Pattern)
        })
        .map_or(
            (
                frame.deck_zoom.pattern_v,
                frame.deck_zoom.pattern_pitch_scroll,
            ),
            |s| (s.pattern_v_zoom, s.pattern_pitch_scroll),
        )
}

pub(super) fn find_arrange_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&ArrangeDeckView> {
    view_for_tile(frame, tile, |view| match view {
        DeckView::Arrange(value) => Some(value),
        _ => None,
    })
}

pub(super) fn find_pattern_view(frame: &FrameView) -> Option<&PatternDeckView> {
    find_pattern_view_for_tile(frame, None)
}
pub(super) fn find_pattern_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&PatternDeckView> {
    view_for_tile(frame, tile, |view| match view {
        DeckView::Pattern(value) => Some(value),
        _ => None,
    })
}

#[cfg(test)]
pub(super) fn find_rack_view(frame: &FrameView) -> Option<&RackLensView> {
    find_rack_view_for_tile(frame, None)
}
pub(super) fn find_rack_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&RackLensView> {
    view_for_tile(frame, tile, |view| match view {
        DeckView::Rack(value) => Some(value.as_ref()),
        _ => None,
    })
}

pub(super) fn find_sample_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&SampleDeckView> {
    view_for_tile(frame, tile, |view| match view {
        DeckView::Sample(value) => Some(value),
        _ => None,
    })
}

pub(super) fn find_mixer_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&MixerDeckView> {
    view_for_tile(frame, tile, |view| match view {
        DeckView::Mixer(value) => Some(value),
        _ => None,
    })
}

pub(super) fn find_bank_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&cadence_app::view::BankDeckView> {
    view_for_tile(frame, tile, |view| match view {
        DeckView::Bank(value) => Some(value),
        _ => None,
    })
}

pub(super) fn find_macros_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&MacrosDeckView> {
    view_for_tile(frame, tile, |view| match view {
        DeckView::Macros(value) => Some(value),
        _ => None,
    })
}

pub(super) fn find_effect_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&EffectDeckView> {
    view_for_tile(frame, tile, |view| match view {
        DeckView::Effect(value) => Some(value),
        DeckView::Rack(r) => r.focused_effect.as_deref(),
        _ => None,
    })
}

pub(super) fn control_view_is_draggable(ctrl: &ControlView) -> bool {
    ctrl.address
        .is_some_and(|addr| matches!(addr, ParamRef::Macro { .. }) || ctrl.normalized.is_some())
        || (!ctrl.is_chain_item && ctrl.steppable)
}

pub(super) fn pattern_view_can_edit_notes(pat: &PatternDeckView) -> bool {
    matches!(pat.content, PatternContentView::Notes { .. })
        && (pat.editable_literal || pat.is_variation || pat.is_placement_scope)
}

fn find_control_in(controls: &[ControlView], row: usize) -> Option<&ControlView> {
    controls
        .iter()
        .find(|c| c.control_index == row)
        .or_else(|| controls.get(row))
}

pub(super) fn find_control_view(target: HitTarget, frame: &FrameView) -> Option<&ControlView> {
    find_control_view_for_tile(target, None, frame)
}

pub(super) fn find_control_view_for_tile(
    target: HitTarget,
    tile: Option<TileId>,
    frame: &FrameView,
) -> Option<&ControlView> {
    match target {
        HitTarget::Rack(RackHit::ControlRow(row)) => {
            find_control_in(&find_rack_view_for_tile(frame, tile)?.controls, row)
        }
        HitTarget::Effect(EffectHit::ControlRow(row)) => {
            find_control_in(&find_effect_view_for_tile(frame, tile)?.controls, row)
        }
        _ => None,
    }
}

pub(super) fn resolve_control_drag_target_for_tile(
    target: HitTarget,
    tile: Option<TileId>,
    frame: &FrameView,
) -> Option<(Param1DKind, f32)> {
    let ctrl = find_control_view_for_tile(target, tile, frame)?;
    let address = ctrl.address?;
    match address {
        ParamRef::Macro { index } => {
            let start = frame
                .control_norm(address)
                .or(ctrl.normalized)
                .unwrap_or(0.0);
            Some((Param1DKind::Macro(index), start))
        }
        _ if ctrl.normalized.is_some() => {
            let start = frame
                .control_norm(address)
                .or(ctrl.normalized)
                .unwrap_or(0.5);
            Some((Param1DKind::Param(address), start))
        }
        _ => None,
    }
}

pub(super) fn resolve_mixer_send_param_for_tile(
    rack: RackRef,
    send_idx: usize,
    tile: Option<TileId>,
    frame: &FrameView,
) -> Option<(ParamRef, f32)> {
    let ch = find_mixer_view_for_tile(frame, tile)?
        .racks
        .iter()
        .find(|c| c.rack == rack)?;
    let addr = *ch.send_addresses.get(send_idx)?;
    let norm = frame
        .control_norm(addr)
        .or_else(|| ch.sends.get(send_idx).map(|(_, v)| *v))
        .unwrap_or(0.0);
    Some((addr, norm))
}

pub(super) fn is_target_draggable_for_tile(
    target: HitTarget,
    tile: Option<TileId>,
    frame: &FrameView,
) -> bool {
    match target {
        HitTarget::Rack(RackHit::ControlRow(_)) | HitTarget::Effect(EffectHit::ControlRow(_)) => {
            find_control_view_for_tile(target, tile, frame).is_some_and(control_view_is_draggable)
        }
        _ => is_target_draggable(target, frame),
    }
}

pub(super) fn is_target_draggable(target: HitTarget, frame: &FrameView) -> bool {
    match target {
        HitTarget::Chrome(ChromeHit::SplitGutter { .. } | ChromeHit::TileHeader(_))
        | HitTarget::Mixer(
            MixerHit::Fader(_)
            | MixerHit::Pan(_)
            | MixerHit::DetailRow {
                slot: MixerSlot::Send(_),
                ..
            },
        )
        | HitTarget::Macros(MacroHit::Dial(_) | MacroHit::AssignHandle(_))
        | HitTarget::Effect(
            EffectHit::FilterCutoffHandle
            | EffectHit::EqBandHandle(_)
            | EffectHit::DynamicsThresholdHandle
            | EffectHit::DriveHandle,
        )
        | HitTarget::Rack(
            RackHit::FilterHandle { .. }
            | RackHit::EnvPoint { .. }
            | RackHit::ParamDial(_)
            | RackHit::PatchbayPort {
                is_output: true, ..
            },
        )
        | HitTarget::Arrange(
            ArrangeHit::Ruler
            | ArrangeHit::Placement { .. }
            | ArrangeHit::PlacementResizeRight { .. },
        )
        | HitTarget::Pattern(
            PatternHit::StepRuler
            | PatternHit::NoteBar { .. }
            | PatternHit::NoteResizeRight { .. }
            | PatternHit::VelocityStem { .. }
            | PatternHit::ValuePoint { .. }
            | PatternHit::ValueCanvas
            | PatternHit::TransformDial { .. },
        )
        | HitTarget::Sample(
            SampleHit::WaveformCanvas
            | SampleHit::MinimapCanvas
            | SampleHit::ToolbarField(_)
            | SampleHit::CropStart
            | SampleHit::CropEnd
            | SampleHit::LoopStart
            | SampleHit::LoopEnd
            | SampleHit::SliceFlag(_),
        )
        | HitTarget::Orbit(OrbitHit::PhaseHandle { .. }) => true,
        HitTarget::Pattern(PatternHit::PianoRollBody) => {
            find_pattern_view(frame).is_some_and(pattern_view_can_edit_notes)
        }
        HitTarget::Rack(RackHit::ControlRow(_)) | HitTarget::Effect(EffectHit::ControlRow(_)) => {
            find_control_view(target, frame).is_some_and(control_view_is_draggable)
        }
        HitTarget::Radial(RadialHit::Petal(idx)) => matches!(
            frame.overlay.as_ref(),
            Some(OverlayView::Radial(r))
                if matches!(
                    r.petals.get(idx).map(|p| &p.kind),
                    Some(RadialPetalKindView::Sculpt {
                        disabled: false,
                        ..
                    })
                )
        ),
        _ => false,
    }
}

/// True when `Shift + Left-Drag` over `target` initiates rubber-band box multi-selection
/// (leaving knobs, faders, Bode/ADSR handles, resize edges, velocity stems, sample markers,
/// orbit handles, and radial sliders on `0.1×` fine-precision scrub!).
pub(super) fn is_marquee_selectable_target(target: HitTarget) -> bool {
    matches!(
        target,
        HitTarget::Pattern(
            PatternHit::PianoRollBody
                | PatternHit::NoteBar { .. }
                | PatternHit::RhythmPad { .. }
                | PatternHit::ValueCanvas
                | PatternHit::ValuePoint { .. }
        ) | HitTarget::Arrange(
            ArrangeHit::TimelineBody
                | ArrangeHit::LaneTimelineRow { .. }
                | ArrangeHit::Placement { .. }
        ) | HitTarget::Take(TakeHit::BarCard(_))
    )
}

/// Map a hit on a placement (including an offscreen start) onto the same
/// half-open song-step interval used to draw it.
pub(super) fn placement_step_at_x(bounds: Rect, x: f32, start: u32, length: u32) -> u32 {
    let length = length.max(1);
    let fraction = ((x - bounds.x) / bounds.w.max(1.)).clamp(0., 1.);
    start.saturating_add(((fraction * length as f32) as u32).min(length - 1))
}

pub(super) fn arrange_step_at_x(bounds: Rect, x: f32, view: &ArrangeDeckView) -> u32 {
    let steps = view.page_steps.max(1);
    let nx = ((x - bounds.x) / bounds.w.max(1.0)).clamp(0.0, 0.999_999);
    let rel = (nx * steps as f32).floor() as usize;
    (view.page_start_step + rel.min(steps - 1)) as u32
}

pub(super) fn resolve_arrange_lane_row_at(
    lane_id: u64,
    bounds: Rect,
    x: f32,
    tile: Option<TileId>,
    frame: &FrameView,
) -> Option<(u32, Option<(u64, u32)>)> {
    let arr = find_arrange_view_for_tile(frame, tile)?;
    let step = arrange_step_at_x(bounds, x, arr);
    let lane = arr.lanes.iter().find(|l| l.id == lane_id)?;
    let pl = lane
        .placements
        .iter()
        .find(|p| step >= p.start_step && step < p.start_step.saturating_add(p.length_steps));
    Some((step, pl.map(|p| (p.id, p.start_step))))
}

pub(super) fn score_bounds(hits: &HitMap, tile: TileId, hit: ArrangeHit) -> Option<Rect> {
    tile_hits(hits, tile, DeckKind::Arrange)
        .find(|entry| entry.target == HitTarget::Arrange(hit))
        .map(|entry| entry.bounds)
}

/// Where in the song the pointer is. Along the Score's timeline it is the step under the pointer,
/// whatever is drawn there. Spots that show no part of the song have none.
pub(super) fn song_spot_at(
    target: HitTarget,
    x: f32,
    tile: Option<TileId>,
    frame: &FrameView,
    hits: &HitMap,
) -> Option<SongSpot> {
    match target {
        HitTarget::Arrange(
            ArrangeHit::Ruler
            | ArrangeHit::TimelineBody
            | ArrangeHit::LaneTimelineRow { .. }
            | ArrangeHit::SectionBand { .. }
            | ArrangeHit::Placement { .. }
            | ArrangeHit::PlacementResizeRight { .. },
        ) => {
            let timeline = score_timeline(hits, tile?)?;
            let score = find_arrange_view_for_tile(frame, tile)?;
            Some(SongSpot::Step(arrange_step_at_x(timeline, x, score)))
        }
        HitTarget::Arrange(ArrangeHit::FormSectionCard { instance_id, .. }) => {
            Some(SongSpot::Visit(instance_id))
        }
        HitTarget::Take(TakeHit::BarCard(bar)) => Some(SongSpot::TakeBar(bar)),
        HitTarget::Orbit(hit) => {
            orbit_occurrence_at(frame, tile, hit).map(|at| SongSpot::Step(at.song_step))
        }
        _ => None,
    }
}

/// The span of the Score that its visible steps are drawn across.
fn score_timeline(hits: &HitMap, tile: TileId) -> Option<Rect> {
    score_bounds(hits, tile, ArrangeHit::TimelineBody)
        .or_else(|| score_bounds(hits, tile, ArrangeHit::Ruler))
}

pub(super) fn arrange_px_per_step(hits: &HitMap, tile: TileId, frame: &FrameView) -> Option<f32> {
    let arrange = find_arrange_view_for_tile(frame, Some(tile))?;
    let timeline = score_timeline(hits, tile)?;
    let width = timeline.w / arrange.page_steps.max(1) as f32;
    (width.is_finite() && width > 0.0).then_some(width)
}

pub(super) fn pattern_step_at_x(bounds: Rect, x: f32, view: &PatternDeckView) -> usize {
    let last = view.page_start + view.page_steps.saturating_sub(1);
    let step = pattern_unclamped_step_at_x(bounds, x, view);
    (step.max(view.page_start as isize) as usize)
        .min(last)
        .min(view.period.saturating_sub(1))
}

pub(super) fn pattern_unclamped_step_at_x(bounds: Rect, x: f32, view: &PatternDeckView) -> isize {
    let step_w = pattern_step_width(bounds, view);
    let rel = if step_w > 0.0 {
        ((x - bounds.x) / step_w).floor() as isize
    } else {
        0
    };
    (view.page_start as isize).saturating_add(rel)
}

pub(super) fn pattern_midi_at_y(
    bounds: Rect,
    y: f32,
    view: &PatternDeckView,
    v_zoom: f32,
    pitch_scroll: isize,
) -> Option<u8> {
    crate::decks::pattern::PianoRollPitchLayout::from_view(bounds, view, v_zoom, pitch_scroll)
        .map(|layout| layout.midi_at_y(y))
}

pub(super) fn pattern_value_at_y(bounds: Rect, y: f32, unit: ValueUnit, range: (f32, f32)) -> f32 {
    let ny_up = (1.0 - (y - bounds.y) / bounds.h.max(1.0)).clamp(0.0, 1.0);
    match unit {
        ValueUnit::Normalized => ny_up,
        ValueUnit::Degrees => (range.0 + ny_up * (range.1 - range.0)).round(),
    }
}

/// The same hit occurs in every Pattern tile. Bind the gesture to the canvas
/// under its press, independently of focus and hit emission order.
pub(super) fn pattern_canvas_at(
    hits: &HitMap,
    origin: [f32; 2],
    canvas: PatternHit,
) -> Option<Rect> {
    hits.entries()
        .iter()
        .rev()
        .find(|entry| {
            entry.target == HitTarget::Pattern(canvas)
                && if canvas == PatternHit::ValueCanvas {
                    // The handle can extend outside the inset plot and into its clip.
                    HitShape::Rect(entry.clip).contains(origin[0], origin[1])
                } else {
                    entry.contains(origin[0], origin[1])
                }
        })
        .map(|entry| entry.bounds)
}

/// The waveform in the initiating tile defines the time scale of its handles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WaveformAxis {
    bounds: Rect,
    start: usize,
    end: usize,
}

impl WaveformAxis {
    pub(super) fn capture(hits: &HitMap, tile: TileId, view: &SampleDeckView) -> Option<Self> {
        let wave = tile_hits(hits, tile, DeckKind::Sample)
            .find(|entry| entry.target == HitTarget::Sample(SampleHit::WaveformCanvas))?;
        (view.view_end_frame > view.view_start_frame && wave.bounds.w > 0.0).then_some(Self {
            bounds: wave.bounds,
            start: view.view_start_frame,
            end: view.view_end_frame,
        })
    }

    pub(super) fn frames_per_px(self) -> f64 {
        (self.end - self.start) as f64 / f64::from(self.bounds.w)
    }
}

pub(super) fn sample_frame_at_x(
    bounds: Rect,
    x: f32,
    view: &SampleDeckView,
    full_range: bool,
) -> usize {
    if view.total_frames == 0 {
        return 0;
    }
    let nx = ((x - bounds.x) / bounds.w.max(1.0)).clamp(0.0, 1.0);
    if full_range {
        ((nx * view.total_frames.saturating_sub(1) as f32).round() as usize)
            .min(view.total_frames - 1)
    } else {
        let span = view
            .view_end_frame
            .saturating_sub(view.view_start_frame)
            .max(1);
        (view.view_start_frame + (nx * span as f32).round() as usize).min(view.total_frames - 1)
    }
}

pub(super) fn resolve_rack_module_id(
    inst: &RackLensView,
    explicit_module_id: Option<u16>,
    target_tag: ModuleKindTag,
    fallback_param: ModuleParam,
) -> Option<(u16, u16)> {
    let RackLensVisualView::Voice(rack) = &inst.visual else {
        return None;
    };
    let zone_id = rack.active_zone_id;
    if let Some(mid) = explicit_module_id {
        return Some((zone_id, mid));
    }
    match (&rack.visual, target_tag) {
        (ModuleVisualView::Filter { module_id, .. }, ModuleKindTag::Filter) => {
            return Some((zone_id, *module_id));
        }
        (ModuleVisualView::Env { module_id, .. }, ModuleKindTag::Env) => {
            return Some((zone_id, *module_id));
        }
        _ => {}
    }
    if let Some(mod_id) = rack
        .modules
        .iter()
        .find(|m| m.kind == Some(target_tag))
        .and_then(|m| m.module_id)
    {
        return Some((zone_id, mod_id));
    }
    inst.controls.iter().find_map(|c| match c.address {
        Some(ParamRef::Module {
            zone,
            module,
            param,
            ..
        }) if param == fallback_param => Some((zone, module)),
        _ => None,
    })
}

pub(super) fn primary_param_for_hit(target: HitTarget, frame: &FrameView) -> Option<ParamRef> {
    primary_param_for_hit_for_tile(target, None, frame)
}

pub(super) fn primary_param_for_hit_for_tile(
    target: HitTarget,
    tile: Option<TileId>,
    frame: &FrameView,
) -> Option<ParamRef> {
    match target {
        HitTarget::Rack(RackHit::ControlRow(_)) | HitTarget::Effect(EffectHit::ControlRow(_)) => {
            find_control_view_for_tile(target, tile, frame).and_then(|c| c.address)
        }
        HitTarget::Mixer(MixerHit::Fader(rack)) => Some(ParamRef::Out {
            rack,
            param: OutParam::Gain,
        }),
        HitTarget::Mixer(MixerHit::Pan(rack)) => Some(ParamRef::Out {
            rack,
            param: OutParam::Pan,
        }),
        HitTarget::Mixer(MixerHit::DetailRow {
            rack,
            slot: MixerSlot::Send(send_idx),
        }) => resolve_mixer_send_param_for_tile(rack, send_idx, tile, frame).map(|(addr, _)| addr),
        HitTarget::Macros(MacroHit::Dial(index)) => Some(ParamRef::Macro { index }),
        HitTarget::Pattern(PatternHit::TransformDial { node_id, param }) => Some(ParamRef::Node {
            node: node_id,
            param,
        }),
        HitTarget::Rack(RackHit::ParamDial(addr)) => Some(addr),
        HitTarget::Rack(RackHit::PatchbayCable { cable_id }) => {
            find_rack_view_for_tile(frame, tile).and_then(|inst| {
                let rack_id = inst.rack_ref.id()?;
                match &inst.visual {
                    RackLensVisualView::Voice(r) => Some(ParamRef::Cable {
                        rack: rack_id,
                        zone: r.active_zone_id,
                        cable: cable_id,
                    }),
                    RackLensVisualView::Bus(_) | RackLensVisualView::Missing => None,
                }
            })
        }
        HitTarget::Rack(RackHit::FilterHandle { module_id }) => {
            let inst = find_rack_view_for_tile(frame, tile)?;
            let rack_id = inst.rack_ref.id()?;
            let (zone, module) = resolve_rack_module_id(
                inst,
                module_id,
                ModuleKindTag::Filter,
                ModuleParam::Cutoff,
            )?;
            Some(ParamRef::Module {
                rack: rack_id,
                zone,
                module,
                param: ModuleParam::Cutoff,
            })
        }
        HitTarget::Rack(RackHit::EnvPoint { module_id, stage }) => {
            let inst = find_rack_view_for_tile(frame, tile)?;
            let rack_id = inst.rack_ref.id()?;
            let (zone, module) =
                resolve_rack_module_id(inst, module_id, ModuleKindTag::Env, ModuleParam::Attack)?;
            let param = match stage {
                0 | 1 => ModuleParam::Attack,
                2 => ModuleParam::Decay,
                _ => ModuleParam::Release,
            };
            Some(ParamRef::Module {
                rack: rack_id,
                zone,
                module,
                param,
            })
        }
        HitTarget::Effect(h) => {
            let fx = find_effect_view_for_tile(frame, tile)?;
            let param = match h {
                EffectHit::FilterCutoffHandle => EffectParam::Cutoff,
                EffectHit::EqBandHandle(EqBandKind::Hpf) => EffectParam::Hpf,
                EffectHit::EqBandHandle(EqBandKind::Low) => EffectParam::Low,
                EffectHit::EqBandHandle(EqBandKind::Mid) => EffectParam::MidFreq,
                EffectHit::EqBandHandle(EqBandKind::High) => EffectParam::High,
                EffectHit::DynamicsThresholdHandle => match &fx.visual {
                    EffectVisualView::Limiter { .. } => EffectParam::Ceiling,
                    _ => EffectParam::Threshold,
                },
                EffectHit::DriveHandle => EffectParam::Drive,
                _ => return None,
            };
            Some(ParamRef::Effect {
                device: fx.id,
                param,
            })
        }
        _ => None,
    }
}

pub(super) fn build_hovered_context(
    pos: [f32; 2],
    hover: Option<HoverState>,
    frame: &FrameView,
    hits: &HitMap,
) -> cadence_app::pointer::HoveredContext {
    use cadence_app::pointer::{HoverItem, HoveredContext, HoveredEntity};

    let tile = hover.and_then(|h| resolve_tile_at(pos[0], pos[1], h.target, frame, hits));
    let deck = deck_at(pos[0], pos[1], frame, hits);
    let param = hover.and_then(|h| primary_param_for_hit_for_tile(h.target, tile, frame));
    let radial_target = hover.and_then(|h| {
        super::click::radial_target_for_hit_with_param(h.target, h.bounds, pos, tile, param, frame)
    });

    let entity = hover.and_then(|h| match h.target {
        HitTarget::Arrange(
            ArrangeHit::Placement {
                lane_id,
                placement_id,
                start_step,
                ..
            }
            | ArrangeHit::PlacementResizeRight {
                lane_id,
                placement_id,
                start_step,
                ..
            },
        ) => Some(HoveredEntity::ArrangePlacement {
            lane_id,
            placement_id,
            start_step,
        }),
        HitTarget::Arrange(
            ArrangeHit::LaneHeader { lane_id }
            | ArrangeHit::LaneMute { lane_id }
            | ArrangeHit::LaneSolo { lane_id },
        ) => Some(HoveredEntity::ArrangeLane {
            lane_id,
            step: None,
        }),
        HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) => {
            match resolve_arrange_lane_row_at(lane_id, h.bounds, pos[0], tile, frame) {
                Some((_, Some((placement_id, start_step)))) => {
                    Some(HoveredEntity::ArrangePlacement {
                        lane_id,
                        placement_id,
                        start_step,
                    })
                }
                row => Some(HoveredEntity::ArrangeLane {
                    lane_id,
                    step: row.map(|(step, _)| step),
                }),
            }
        }
        HitTarget::Arrange(
            ArrangeHit::SectionBand { instance_id }
            | ArrangeHit::FormSectionCard { instance_id, .. },
        ) => Some(HoveredEntity::ArrangeSection { instance_id }),
        HitTarget::Arrange(ArrangeHit::Ruler | ArrangeHit::TimelineBody) => {
            find_arrange_view_for_tile(frame, tile).map(|arr| HoveredEntity::ArrangeStep {
                step: arrange_step_at_x(h.bounds, pos[0], arr),
            })
        }
        HitTarget::Pattern(pat_hit) => {
            let node_id = find_pattern_view_for_tile(frame, tile)
                .and_then(|p| p.node_id)
                .or(frame.interaction.selected_node);
            match pat_hit {
                PatternHit::NoteBar { step, voice, .. }
                | PatternHit::NoteResizeRight { step, voice, .. }
                | PatternHit::VelocityStem { step, voice } => {
                    node_id.map(|node_id| HoveredEntity::PatternNote {
                        node_id,
                        step,
                        voice,
                    })
                }
                PatternHit::RhythmPad { step } | PatternHit::ValuePoint { index: step } => {
                    node_id.map(|node_id| HoveredEntity::PatternStep { node_id, step })
                }
                PatternHit::StepRuler | PatternHit::PianoRollBody | PatternHit::ValueCanvas => {
                    find_pattern_view_for_tile(frame, tile).and_then(|pat| {
                        node_id.map(|node_id| HoveredEntity::PatternStep {
                            node_id,
                            step: pattern_step_at_x(h.bounds, pos[0], pat),
                        })
                    })
                }
                PatternHit::SourceChip { node_id }
                | PatternHit::StageChip { node_id, .. }
                | PatternHit::SideInput { node_id, .. }
                | PatternHit::MonitorHeader { node_id, .. }
                | PatternHit::PatchbayNode { node_id, .. }
                | PatternHit::TraceStep { node_id, .. } => {
                    Some(HoveredEntity::PatternSource { node_id })
                }
                PatternHit::MaterialTab { .. }
                | PatternHit::StageBypass { .. }
                | PatternHit::StageMonitorPin { .. }
                | PatternHit::AddStage { .. }
                | PatternHit::SideInputSwap { .. }
                | PatternHit::EditScope { .. }
                | PatternHit::ForkCopy { .. }
                | PatternHit::ClearScopeOverride { .. }
                | PatternHit::UsesBadge { .. }
                | PatternHit::TraceToggle { .. }
                | PatternHit::MonitorUnpin { .. }
                | PatternHit::PatchbaySidePort { .. }
                | PatternHit::NewMaterialButton { .. }
                | PatternHit::BranchButton { .. }
                | PatternHit::TransformDial { .. }
                | PatternHit::TransformBypass { .. }
                | PatternHit::TransformModeCycle { .. }
                | PatternHit::ComposeToggle
                | PatternHit::GhostsToggle
                | PatternHit::ComposePetal(_)
                | PatternHit::TupletOption(_)
                | PatternHit::TupletBackdrop => None,
            }
        }
        HitTarget::Rack(rack_hit) => {
            let rack = find_rack_view_for_tile(frame, tile).and_then(|i| {
                let rack_id = i.rack_ref.id()?;
                match &i.visual {
                    RackLensVisualView::Voice(r) => Some((rack_id, r.as_ref())),
                    RackLensVisualView::Bus(_) | RackLensVisualView::Missing => None,
                }
            });
            match rack_hit {
                RackHit::BrowseModule(slot) | RackHit::ModulePill(slot) => {
                    rack.and_then(|(rack_id, r)| {
                        r.modules
                            .get(slot)
                            .and_then(|m| m.module_id)
                            .map(|module_id| HoveredEntity::RackModule {
                                rack_id,
                                zone_id: r.active_zone_id,
                                module_id,
                                panel_slot: Some(slot),
                                patchbay_pos: None,
                            })
                    })
                }
                RackHit::PatchbayNode {
                    col,
                    row,
                    module_id,
                } => rack.map(|(rack_id, r)| HoveredEntity::RackModule {
                    rack_id,
                    zone_id: r.active_zone_id,
                    module_id,
                    panel_slot: None,
                    patchbay_pos: Some((col, row)),
                }),
                RackHit::PatchbayPort { module_id, .. }
                | RackHit::OpenSampleDeck { module_id }
                | RackHit::ModuleBypass(module_id) => {
                    rack.map(|(rack_id, r)| HoveredEntity::RackModule {
                        rack_id,
                        zone_id: r.active_zone_id,
                        module_id,
                        panel_slot: None,
                        patchbay_pos: None,
                    })
                }
                RackHit::ZonePill(zone_idx)
                | RackHit::KitZoneCard(zone_idx)
                | RackHit::ZoneMute(zone_idx)
                | RackHit::ZoneSolo(zone_idx) => rack.and_then(|(rack_id, r)| {
                    r.zones.get(zone_idx).map(|z| HoveredEntity::RackZone {
                        rack_id,
                        zone_id: z.id,
                        zone_idx,
                    })
                }),
                RackHit::ZoneBlock { zone_id } => rack.and_then(|(rack_id, r)| {
                    r.zones
                        .iter()
                        .position(|z| z.id == zone_id)
                        .map(|zone_idx| HoveredEntity::RackZone {
                            rack_id,
                            zone_id,
                            zone_idx,
                        })
                }),
                RackHit::PatchbayCable { cable_id } => {
                    rack.map(|(rack_id, r)| HoveredEntity::RackCable {
                        rack_id,
                        zone_id: r.active_zone_id,
                        cable_id,
                    })
                }
                RackHit::ControlRow(row) => Some(HoveredEntity::ControlRow {
                    deck: DeckKind::Rack,
                    row,
                }),
                RackHit::ChainEffect(device_id) | RackHit::ChainEffectBypass(device_id) => frame
                    .effect_owner(device_id)
                    .map(|rack| HoveredEntity::Effect { rack, device_id }),
                RackHit::ModulatorPill(modulator)
                | RackHit::ModulatorBypass(modulator)
                | RackHit::ModulatorTriggerLane(modulator) => find_rack_view_for_tile(frame, tile)
                    .map(|r| HoveredEntity::RackModulator {
                        rack: r.rack_ref,
                        modulator,
                    }),
                RackHit::ChainOverview
                | RackHit::ChainOut
                | RackHit::AddChainEffect
                | RackHit::AddModulator
                | RackHit::AddModLink(_)
                | RackHit::RemoveModLink(_)
                | RackHit::ParamDial(_)
                | RackHit::Tab(_)
                | RackHit::ToggleKitGrid
                | RackHit::ScrollQuickStrip { .. }
                | RackHit::FilterHandle { .. }
                | RackHit::EnvPoint { .. } => None,
            }
        }
        HitTarget::Effect(EffectHit::ControlRow(row)) => Some(HoveredEntity::ControlRow {
            deck: DeckKind::Effect,
            row,
        }),
        HitTarget::Effect(_) => find_effect_view_for_tile(frame, tile).and_then(|fx| {
            frame.effect_owner(fx.id).map(|rack| HoveredEntity::Effect {
                rack,
                device_id: fx.id,
            })
        }),
        HitTarget::Mixer(hit) => {
            let (rack, slot) = match hit {
                MixerHit::Strip(rack) | MixerHit::Mute(rack) | MixerHit::Solo(rack) => (rack, None),
                MixerHit::Fader(rack) => (rack, Some(MixerSlot::Fader)),
                MixerHit::Pan(rack) => (rack, Some(MixerSlot::Pan)),
                MixerHit::DetailRow { rack, slot } => (rack, Some(slot)),
            };
            let tile = tile?;
            if !hits.lens_matches(frame, tile) {
                return None;
            }
            frame.lens_hover(tile, HoverItem::Mixer { rack, slot })
        }
        HitTarget::Sample(SampleHit::SliceFlag(index)) => {
            frame.lens_hover(tile?, HoverItem::SampleSlice(index))
        }
        HitTarget::Sample(SampleHit::WaveformCanvas | SampleHit::MinimapCanvas) => {
            let sample = find_sample_view_for_tile(frame, tile)?;
            let cursor = sample_frame_at_x(
                h.bounds,
                pos[0],
                sample,
                matches!(h.target, HitTarget::Sample(SampleHit::MinimapCanvas)),
            );
            frame.lens_hover(tile?, HoverItem::SampleFrame(cursor))
        }
        HitTarget::Sample(SampleHit::ToolbarField(index)) => {
            frame.lens_hover(tile?, HoverItem::SampleToolbar(index))
        }
        HitTarget::Devices(DevicesHit::Row(row)) => Some(HoveredEntity::DevicesRow { row }),
        HitTarget::Bank(BankHit::SectionsPane) => {
            Some(HoveredEntity::BankPane(cadence_app::BankPane::Sections))
        }
        HitTarget::Bank(BankHit::LaunchPane) => {
            Some(HoveredEntity::BankPane(cadence_app::BankPane::Launch))
        }
        HitTarget::Bank(BankHit::MaterialPane) => {
            Some(HoveredEntity::BankPane(cadence_app::BankPane::Material))
        }
        HitTarget::Bank(BankHit::SectionPill(index)) => Some(HoveredEntity::BankSection { index }),
        HitTarget::Bank(BankHit::LaunchSlot { lane_idx, slot_idx }) => {
            Some(HoveredEntity::BankSlot { lane_idx, slot_idx })
        }
        HitTarget::Bank(BankHit::MaterialRow(index)) => Some(HoveredEntity::BankMaterial { index }),
        HitTarget::Bank(BankHit::EmptyCreate { material }) => {
            Some(HoveredEntity::BankPane(if material {
                cadence_app::BankPane::Material
            } else {
                cadence_app::BankPane::Launch
            }))
        }
        HitTarget::Macros(MacroHit::Dial(index) | MacroHit::AssignHandle(index)) => {
            Some(HoveredEntity::MacroSlot {
                index,
                binding: None,
            })
        }
        HitTarget::Macros(MacroHit::ScrollStrip { target_first }) => {
            Some(HoveredEntity::MacroSlot {
                index: target_first.min(7) as u8,
                binding: None,
            })
        }
        HitTarget::Macros(MacroHit::BindingRow {
            macro_index,
            binding_index,
        }) => Some(HoveredEntity::MacroSlot {
            index: macro_index,
            binding: Some(binding_index),
        }),
        HitTarget::Graph(GraphHit::SignalNode { col, row } | GraphHit::CompNode { col, row }) => {
            frame.lens_hover(tile?, HoverItem::GraphNode { col, row })
        }
        HitTarget::Graph(GraphHit::SignalCable(index)) => {
            frame.lens_hover(tile?, HoverItem::SignalCable(index))
        }
        HitTarget::Take(TakeHit::BarCard(bar_index)) => Some(HoveredEntity::TakeBar { bar_index }),
        HitTarget::Orbit(hit) => {
            orbit_occurrence_at(frame, tile, hit).map(HoveredEntity::OrbitPlacement)
        }
        // Controls and empty space are not objects, so a key there acts on the selection.
        HitTarget::Arrange(
            ArrangeHit::AddLaneButton
            | ArrangeHit::FormToggle(_)
            | ArrangeHit::AddSectionButton
            | ArrangeHit::CompareToggle
            | ArrangeHit::InlineTab(_)
            | ArrangeHit::InlinePlacementPhase { .. }
            | ArrangeHit::InlinePlacementOwn { .. }
            | ArrangeHit::InlinePlacementReplace { .. }
            | ArrangeHit::InlinePlacementLocal { .. }
            | ArrangeHit::InlinePlacementOpenRack { .. }
            | ArrangeHit::InlineSectionLoop { .. }
            | ArrangeHit::InlineSectionDup { .. }
            | ArrangeHit::InlineSectionEdit { .. }
            | ArrangeHit::InlineOpenOrbit { .. }
            | ArrangeHit::InlineLaneReplaceRack { .. }
            | ArrangeHit::InlineLaneTranspose { .. },
        )
        | HitTarget::Sample(
            SampleHit::CropStart
            | SampleHit::CropEnd
            | SampleHit::LoopStart
            | SampleHit::LoopEnd
            | SampleHit::ToggleLoop
            | SampleHit::ToggleSnapZero
            | SampleHit::RiffSyncButton
            | SampleHit::WavEditButton
            | SampleHit::SliceActionButton
            | SampleHit::Browse,
        )
        | HitTarget::Graph(GraphHit::ModeToggle(_) | GraphHit::Canvas)
        | HitTarget::Take(TakeHit::ArmToggle | TakeHit::SaveAs)
        | HitTarget::Devices(DevicesHit::Tab(_))
        | HitTarget::Chrome(_)
        | HitTarget::Overlay(_)
        | HitTarget::Radial(_) => None,
    });

    HoveredContext {
        cursor_pos: pos,
        tile,
        deck,
        entity,
        param,
        radial_target,
    }
}

#[cfg(test)]
mod orbit_tests {
    use super::*;
    use cadence_app::pointer::ScoreOp;
    use cadence_core::material::Project;
    use cadence_core::runtime::AudioSnapshot;

    #[test]
    fn phase_handle_and_part_pill_resolve_the_same_projected_occurrence() {
        let project = Project::demo();
        let instance_id = project.instances[0].id;
        let mut app = App::new_in_memory(project, "orbit.json".into()).unwrap();
        app.apply_pointer_op(ScoreOp::OpenArrangeSection { instance_id })
            .unwrap();
        let frame = app.frame_view(&AudioSnapshot::default(), "");
        let (tile, ring) = frame
            .decks
            .iter()
            .find_map(|deck| match &deck.view {
                DeckView::Orbit(orbit) => orbit.rings.first().map(|ring| (deck.id, ring)),
                _ => None,
            })
            .unwrap();
        let expected = ring.occurrence();
        assert_eq!(expected.visit, Some(instance_id));
        for hit in [
            OrbitHit::PhaseHandle {
                placement_id: ring.placement_id,
                cycle_steps: ring.cycle_steps,
                center_x_bits: 0,
                center_y_bits: 0,
            },
            OrbitHit::PartPill {
                lane_id: ring.lane_id,
                placement_id: ring.placement_id,
                start_step: ring.start_step,
            },
        ] {
            assert_eq!(orbit_occurrence_at(&frame, Some(tile), hit), Some(expected));
            assert_eq!(
                orbit_occurrence_at(&frame, Some(TileId(u32::MAX)), hit),
                None
            );
        }
    }
}
