//! Hit-target cursor hints, deck/control coordinate resolution, and port snapping.
use super::*;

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
            ChromeHit::PlayToggle
            | ChromeHit::ModeToggle
            | ChromeHit::ClipClear
            | ChromeHit::FollowToggle
            | ChromeHit::SongPropsOpen
            | ChromeHit::FileHubOpen
            | ChromeHit::PaletteOpen
            | ChromeHit::HelpOpen
            | ChromeHit::PresetPill(_)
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
            | ArrangeHit::EmptyCreate
            | ArrangeHit::AddLaneButton
            | ArrangeHit::FormToggle(_)
            | ArrangeHit::FormSectionCard { .. }
            | ArrangeHit::AddSectionButton => PointerCursorKind::Pointer,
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
            | PatternHit::TreeToggle(_)
            | PatternHit::TreeNode { .. }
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
        HitTarget::Object(h) => match h {
            ObjectHit::ControlRow(_) => {
                if find_control_view(target, frame).is_some_and(control_view_is_draggable) {
                    PointerCursorKind::NsResize
                } else {
                    PointerCursorKind::Pointer
                }
            }
            ObjectHit::OrbitPhaseHandle { .. } => PointerCursorKind::Grab,
            ObjectHit::StageMode(_)
            | ObjectHit::WrapChain
            | ObjectHit::OrbitPartPill { .. }
            | ObjectHit::ExceptionBar { .. } => PointerCursorKind::Pointer,
        },
        HitTarget::Overlay(h) => match h {
            OverlayHit::Backdrop | OverlayHit::Card => PointerCursorKind::Default,
            OverlayHit::Tab(_)
            | OverlayHit::Search
            | OverlayHit::Row(_)
            | OverlayHit::FieldRow(_)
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
        HitTarget::Rack(_) => Some(DeckKind::Rack),
        HitTarget::Effect(_) => Some(DeckKind::Effect),
        HitTarget::Mixer(_) => Some(DeckKind::Mixer),
        HitTarget::Sample(_) => Some(DeckKind::Sample),
        HitTarget::Bank(_) => Some(DeckKind::Bank),
        HitTarget::Graph(_) => Some(DeckKind::Graph),
        HitTarget::Macros(_) => Some(DeckKind::Macros),
        HitTarget::Devices(_) => Some(DeckKind::Midi),
        HitTarget::Take(_) => Some(DeckKind::Take),
        HitTarget::Object(_) => None,
        HitTarget::Chrome(_) | HitTarget::Overlay(_) | HitTarget::Radial(_) => None,
    }
}

pub(super) fn resolve_tile_at(
    x: f32,
    y: f32,
    target: HitTarget,
    frame: &FrameView,
    hits: &HitMap,
) -> Option<TileId> {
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
            return Some(tile);
        }
    }
    if let Some(kind) = deck_kind_for_target(target) {
        if let Some(slot) = frame.decks.iter().find(|d| d.kind == kind) {
            return Some(slot.id);
        }
    }
    if matches!(target, HitTarget::Object(_)) {
        if let Some(slot) = frame
            .decks
            .iter()
            .find(|d| matches!(d.view, DeckView::Object(_)))
        {
            return Some(slot.id);
        }
    }
    None
}

pub(super) fn resolve_deck_at(x: f32, y: f32, frame: &FrameView, hits: &HitMap) -> DeckKind {
    for entry in hits.hit_test_all(x, y) {
        if let Some(kind) = deck_kind_for_target(entry.target) {
            return kind;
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
                return slot.kind;
            }
        }
        if matches!(entry.target, HitTarget::Object(_)) {
            if let Some(slot) = frame
                .decks
                .iter()
                .find(|d| matches!(d.view, DeckView::Object(_)))
            {
                return slot.kind;
            }
        }
    }
    frame
        .decks
        .iter()
        .find(|d| d.focused)
        .map_or(DeckKind::Arrange, |d| d.kind)
}

pub(super) fn find_arrange_view(frame: &FrameView) -> Option<&ArrangeDeckView> {
    find_arrange_view_for_tile(frame, None)
}

pub(super) fn find_arrange_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&ArrangeDeckView> {
    tile.and_then(|id| {
        frame
            .decks
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| match &d.view {
                DeckView::Arrange(v) => Some(v),
                _ => None,
            })
    })
    .or_else(|| {
        frame
            .decks
            .iter()
            .find(|d| d.focused)
            .and_then(|d| match &d.view {
                DeckView::Arrange(v) => Some(v),
                _ => None,
            })
    })
    .or_else(|| {
        frame.decks.iter().find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
    })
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

pub(super) fn find_pattern_view(frame: &FrameView) -> Option<&PatternDeckView> {
    find_pattern_view_for_tile(frame, None)
}

pub(super) fn find_pattern_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&PatternDeckView> {
    tile.and_then(|id| {
        frame
            .decks
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| match &d.view {
                DeckView::Pattern(v) => Some(v),
                _ => None,
            })
    })
    .or_else(|| {
        frame
            .decks
            .iter()
            .find(|d| d.focused)
            .and_then(|d| match &d.view {
                DeckView::Pattern(v) => Some(v),
                _ => None,
            })
    })
    .or_else(|| {
        frame.decks.iter().find_map(|d| match &d.view {
            DeckView::Pattern(v) => Some(v),
            _ => None,
        })
    })
}

pub(super) fn find_rack_view(frame: &FrameView) -> Option<&RackLensView> {
    find_rack_view_for_tile(frame, None)
}

pub(super) fn find_rack_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&RackLensView> {
    tile.and_then(|id| {
        frame
            .decks
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| match &d.view {
                DeckView::Rack(v) => Some(v.as_ref()),
                _ => None,
            })
    })
    .or_else(|| {
        frame
            .decks
            .iter()
            .find(|d| d.focused)
            .and_then(|d| match &d.view {
                DeckView::Rack(v) => Some(v.as_ref()),
                _ => None,
            })
    })
    .or_else(|| {
        frame.decks.iter().find_map(|d| match &d.view {
            DeckView::Rack(v) => Some(v.as_ref()),
            _ => None,
        })
    })
}

pub(super) fn find_effect_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&EffectDeckView> {
    fn extract(view: &DeckView) -> Option<&EffectDeckView> {
        match view {
            DeckView::Effect(v) => Some(v),
            DeckView::Rack(r) => r.focused_effect.as_deref(),
            _ => None,
        }
    }
    tile.and_then(|id| {
        frame
            .decks
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| extract(&d.view))
    })
    .or_else(|| {
        frame
            .decks
            .iter()
            .find(|d| d.focused)
            .and_then(|d| extract(&d.view))
    })
    .or_else(|| frame.decks.iter().find_map(|d| extract(&d.view)))
}

pub(super) fn find_mixer_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&MixerDeckView> {
    tile.and_then(|id| {
        frame
            .decks
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| match &d.view {
                DeckView::Mixer(v) => Some(v),
                _ => None,
            })
    })
    .or_else(|| {
        frame
            .decks
            .iter()
            .find(|d| d.focused)
            .and_then(|d| match &d.view {
                DeckView::Mixer(v) => Some(v),
                _ => None,
            })
    })
    .or_else(|| {
        frame.decks.iter().find_map(|d| match &d.view {
            DeckView::Mixer(v) => Some(v),
            _ => None,
        })
    })
}

pub(super) fn find_sample_view(frame: &FrameView) -> Option<&SampleDeckView> {
    find_sample_view_for_tile(frame, None)
}

pub(super) fn find_sample_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&SampleDeckView> {
    tile.and_then(|id| {
        frame
            .decks
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| match &d.view {
                DeckView::Sample(v) => Some(v),
                _ => None,
            })
    })
    .or_else(|| {
        frame
            .decks
            .iter()
            .find(|d| d.focused)
            .and_then(|d| match &d.view {
                DeckView::Sample(v) => Some(v),
                _ => None,
            })
    })
    .or_else(|| {
        frame.decks.iter().find_map(|d| match &d.view {
            DeckView::Sample(v) => Some(v),
            _ => None,
        })
    })
}

pub(super) fn find_macros_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&MacrosDeckView> {
    tile.and_then(|id| {
        frame
            .decks
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| match &d.view {
                DeckView::Macros(v) => Some(v),
                _ => None,
            })
    })
    .or_else(|| {
        frame
            .decks
            .iter()
            .find(|d| d.focused)
            .and_then(|d| match &d.view {
                DeckView::Macros(v) => Some(v),
                _ => None,
            })
    })
    .or_else(|| {
        frame.decks.iter().find_map(|d| match &d.view {
            DeckView::Macros(v) => Some(v),
            _ => None,
        })
    })
}

pub(super) fn find_object_view_for_tile(
    frame: &FrameView,
    tile: Option<TileId>,
) -> Option<&cadence_app::view::ObjectDeckView> {
    tile.and_then(|id| {
        frame
            .decks
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| match &d.view {
                DeckView::Object(v) => Some(v),
                _ => None,
            })
    })
    .or_else(|| {
        frame
            .decks
            .iter()
            .find(|d| d.focused)
            .and_then(|d| match &d.view {
                DeckView::Object(v) => Some(v),
                _ => None,
            })
    })
    .or_else(|| {
        frame.decks.iter().find_map(|d| match &d.view {
            DeckView::Object(v) => Some(v),
            _ => None,
        })
    })
}

pub(super) fn control_view_is_draggable(ctrl: &ControlView) -> bool {
    ctrl.address
        .is_some_and(|addr| matches!(addr, ParamAddress::Macro { .. }) || ctrl.normalized.is_some())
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
        HitTarget::Object(ObjectHit::ControlRow(row)) => {
            find_control_in(&find_object_view_for_tile(frame, tile)?.controls, row)
        }
        _ => None,
    }
}

pub(super) fn resolve_control_drag_target_for_tile(
    target: HitTarget,
    tile: Option<TileId>,
    app: &App,
    frame: &FrameView,
) -> Option<(Param1DKind, f32)> {
    let ctrl = find_control_view_for_tile(target, tile, frame)?;
    let address = ctrl.address?;
    match address {
        ParamAddress::Macro { index } => {
            let start = app
                .read_param_normalized(address)
                .or(ctrl.normalized)
                .unwrap_or(0.0);
            Some((Param1DKind::Macro(index), start))
        }
        _ if ctrl.normalized.is_some() => {
            let start = app
                .read_param_normalized(address)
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
    app: &App,
    frame: &FrameView,
) -> Option<(ParamAddress, f32)> {
    let ch = find_mixer_view_for_tile(frame, tile)?
        .racks
        .iter()
        .find(|c| c.rack == rack)?;
    let addr = *ch.send_addresses.get(send_idx)?;
    let norm = app
        .read_param_normalized(addr)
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
        HitTarget::Rack(RackHit::ControlRow(_))
        | HitTarget::Effect(EffectHit::ControlRow(_))
        | HitTarget::Object(ObjectHit::ControlRow(_)) => {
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
        | HitTarget::Object(ObjectHit::OrbitPhaseHandle { .. }) => true,
        HitTarget::Pattern(PatternHit::PianoRollBody) => {
            find_pattern_view(frame).is_some_and(pattern_view_can_edit_notes)
        }
        HitTarget::Rack(RackHit::ControlRow(_))
        | HitTarget::Effect(EffectHit::ControlRow(_))
        | HitTarget::Object(ObjectHit::ControlRow(_)) => {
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
    frame: &FrameView,
) -> Option<(u32, Option<(u64, u32)>)> {
    let arr = find_arrange_view(frame)?;
    let step = arrange_step_at_x(bounds, x, arr);
    let lane = arr.lanes.iter().find(|l| l.id == lane_id)?;
    let pl = lane
        .placements
        .iter()
        .find(|p| step >= p.start_step && step < p.start_step.saturating_add(p.length_steps));
    Some((step, pl.map(|p| (p.id, p.start_step))))
}

pub(super) fn arrange_px_per_step(
    hits: &HitMap,
    fallback_bounds: Rect,
    length_steps: u32,
    frame: &FrameView,
) -> f32 {
    if let Some(arrange) = find_arrange_view(frame) {
        let steps = arrange.page_steps.max(1) as f32;
        if let Some(body) = hits
            .find_target(HitTarget::Arrange(ArrangeHit::TimelineBody))
            .or_else(|| hits.find_target(HitTarget::Arrange(ArrangeHit::Ruler)))
        {
            if body.bounds.w > 1.0 {
                return (body.bounds.w / steps).max(1.0);
            }
        }
    }
    if length_steps > 0 && fallback_bounds.w > 1.0 {
        (fallback_bounds.w / length_steps as f32).max(1.0)
    } else {
        16.0
    }
}

pub(super) fn pattern_step_at_x(bounds: Rect, x: f32, view: &PatternDeckView) -> usize {
    let steps = view.page_steps.max(1);
    let nx = ((x - bounds.x) / bounds.w.max(1.0)).clamp(0.0, 0.999_999);
    let rel = (nx * steps as f32).floor() as usize;
    (view.page_start + rel.min(steps - 1)).min(view.period.saturating_sub(1))
}

pub(super) fn pattern_unclamped_step_at_x(bounds: Rect, x: f32, view: &PatternDeckView) -> isize {
    let steps = view.page_steps.max(1) as f32;
    let nx = (x - bounds.x) / bounds.w.max(1.0);
    let rel = (nx * steps).floor() as isize;
    view.page_start as isize + rel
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

pub(super) fn pattern_px_per_step(hits: &HitMap, frame: &FrameView) -> f32 {
    if let Some(pat) = find_pattern_view(frame) {
        let steps = pat.page_steps.max(1) as f32;
        if let Some(body) = hits
            .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
            .or_else(|| hits.find_target(HitTarget::Pattern(PatternHit::StepRuler)))
        {
            if body.bounds.w > 1.0 {
                return (body.bounds.w / steps).max(2.0);
            }
        }
    }
    24.0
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
        Some(ParamAddress::Module {
            zone,
            module,
            param,
            ..
        }) if param == fallback_param => Some((zone, module)),
        _ => None,
    })
}

pub(super) fn find_nearest_input_port(
    from_module: u16,
    pos: [f32; 2],
    hits: &HitMap,
) -> Option<(u16, Option<u8>, [f32; 2])> {
    let mut best: Option<(u16, Option<u8>, [f32; 2], f32)> = None;
    for entry in hits.entries() {
        let HitTarget::Rack(RackHit::PatchbayPort {
            module_id,
            is_output: false,
            port_index,
        }) = entry.target
        else {
            continue;
        };
        if module_id == from_module {
            continue;
        }
        let anchor = entry.shape.anchor_point();
        let dist = if entry.contains(pos[0], pos[1]) {
            0.0
        } else {
            (pos[0] - anchor[0]).hypot(pos[1] - anchor[1])
        };
        if dist <= MAGNETIC_PORT_SNAP_RADIUS_PX
            && best.is_none_or(|(_, _, _, best_d)| dist < best_d)
        {
            best = Some((module_id, port_index, anchor, dist));
        }
    }
    best.map(|(id, port_idx, anchor, _)| (id, port_idx, anchor))
}

pub(super) fn primary_param_for_hit(
    target: HitTarget,
    app: &App,
    frame: &FrameView,
) -> Option<ParamAddress> {
    primary_param_for_hit_for_tile(target, None, app, frame)
}

pub(super) fn primary_param_for_hit_for_tile(
    target: HitTarget,
    tile: Option<TileId>,
    app: &App,
    frame: &FrameView,
) -> Option<ParamAddress> {
    match target {
        HitTarget::Rack(RackHit::ControlRow(_))
        | HitTarget::Effect(EffectHit::ControlRow(_))
        | HitTarget::Object(ObjectHit::ControlRow(_)) => {
            find_control_view_for_tile(target, tile, frame).and_then(|c| c.address)
        }
        HitTarget::Mixer(MixerHit::Fader(rack)) => Some(ParamAddress::Out {
            rack,
            param: OutParam::Gain,
        }),
        HitTarget::Mixer(MixerHit::Pan(rack)) => Some(ParamAddress::Out {
            rack,
            param: OutParam::Pan,
        }),
        HitTarget::Mixer(MixerHit::DetailRow {
            rack,
            slot: MixerSlot::Send(send_idx),
        }) => resolve_mixer_send_param_for_tile(rack, send_idx, tile, app, frame)
            .map(|(addr, _)| addr),
        HitTarget::Macros(MacroHit::Dial(index)) => Some(ParamAddress::Macro { index }),
        HitTarget::Pattern(PatternHit::TransformDial { node_id, param }) => {
            Some(ParamAddress::Node {
                node: node_id,
                param,
            })
        }
        HitTarget::Rack(RackHit::ParamDial(addr)) => Some(addr),
        HitTarget::Rack(RackHit::PatchbayCable { cable_id }) => {
            find_rack_view_for_tile(frame, tile).and_then(|inst| {
                let rack_id = inst.rack_ref.id()?;
                match &inst.visual {
                    RackLensVisualView::Voice(r) => Some(ParamAddress::Cable {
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
            Some(ParamAddress::Module {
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
            Some(ParamAddress::Module {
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
            Some(ParamAddress::Effect {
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
    app: &App,
    frame: &FrameView,
    hits: &HitMap,
) -> cadence_app::pointer::HoveredContext {
    use cadence_app::pointer::{HoveredContext, HoveredEntity};

    let tile = hover.and_then(|h| resolve_tile_at(pos[0], pos[1], h.target, frame, hits));
    let deck = resolve_deck_at(pos[0], pos[1], frame, hits);
    let param = hover.and_then(|h| primary_param_for_hit_for_tile(h.target, tile, app, frame));
    let radial_target = hover.and_then(|h| {
        super::click::radial_target_for_hit_with_param(
            h.target, h.bounds, pos, tile, param, app, frame,
        )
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
        ) => Some(HoveredEntity::ArrangeLane { lane_id }),
        HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) => {
            match resolve_arrange_lane_row_at(lane_id, h.bounds, pos[0], frame) {
                Some((_, Some((placement_id, start_step)))) => {
                    Some(HoveredEntity::ArrangePlacement {
                        lane_id,
                        placement_id,
                        start_step,
                    })
                }
                _ => Some(HoveredEntity::ArrangeLane { lane_id }),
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
                .or(app.selected_node());
            match pat_hit {
                PatternHit::NoteBar { step, voice, midi } => {
                    node_id.map(|node_id| HoveredEntity::PatternNote {
                        node_id,
                        step,
                        voice,
                        midi,
                    })
                }
                PatternHit::NoteResizeRight { step, .. }
                | PatternHit::VelocityStem { step, .. }
                | PatternHit::RhythmPad { step }
                | PatternHit::ValuePoint { index: step } => {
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
                PatternHit::SourceChip { node_id } | PatternHit::TreeNode { node_id, .. } => {
                    Some(HoveredEntity::PatternSource { node_id })
                }
                _ => None,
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
                RackHit::ModulePill(slot) => rack.and_then(|(rack_id, r)| {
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
                }),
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
                RackHit::ChainEffect(device_id) | RackHit::ChainEffectBypass(device_id) => app
                    .effect(device_id)
                    .map(|(rack, _)| HoveredEntity::Effect { rack, device_id }),
                RackHit::ChainOverview
                | RackHit::ChainOut
                | RackHit::AddChainEffect
                | RackHit::ModulatorPill(_)
                | RackHit::ModulatorBypass(_)
                | RackHit::ModulatorTriggerLane(_)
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
            app.effect(fx.id).map(|(rack, _)| HoveredEntity::Effect {
                rack,
                device_id: fx.id,
            })
        }),
        HitTarget::Mixer(mix_hit) => match mix_hit {
            MixerHit::Strip(rack) | MixerHit::Mute(rack) | MixerHit::Solo(rack) => {
                Some(HoveredEntity::MixerRack { rack, slot: None })
            }
            MixerHit::Fader(rack) => Some(HoveredEntity::MixerRack {
                rack,
                slot: Some(MixerSlot::Fader),
            }),
            MixerHit::Pan(rack) => Some(HoveredEntity::MixerRack {
                rack,
                slot: Some(MixerSlot::Pan),
            }),
            MixerHit::DetailRow { rack, slot } => Some(HoveredEntity::MixerRack {
                rack,
                slot: Some(slot),
            }),
        },
        HitTarget::Sample(SampleHit::SliceFlag(slice_index)) => {
            find_sample_view_for_tile(frame, tile).map(|s| HoveredEntity::SampleSlice {
                rack_id: s.rack_id,
                zone_id: s.zone_id,
                module_id: s.module_id,
                slice_index,
            })
        }
        HitTarget::Sample(SampleHit::WaveformCanvas | SampleHit::MinimapCanvas) => {
            find_sample_view_for_tile(frame, tile).map(|s| HoveredEntity::SampleWave {
                rack_id: s.rack_id,
                zone_id: s.zone_id,
                module_id: s.module_id,
                frame: sample_frame_at_x(
                    h.bounds,
                    pos[0],
                    s,
                    matches!(h.target, HitTarget::Sample(SampleHit::MinimapCanvas)),
                ),
            })
        }
        HitTarget::Sample(SampleHit::ToolbarField(field_idx)) => {
            Some(HoveredEntity::SampleToolbar { field_idx })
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
        HitTarget::Graph(GraphHit::SignalNode { col, row }) => {
            Some(HoveredEntity::GraphSignalNode { col, row })
        }
        HitTarget::Graph(GraphHit::SignalCable(index)) => {
            Some(HoveredEntity::GraphSignalCable { index })
        }
        HitTarget::Graph(GraphHit::CompNode { col, row }) => {
            Some(HoveredEntity::GraphCompNode { col, row })
        }
        HitTarget::Take(TakeHit::BarCard(bar_index)) => Some(HoveredEntity::TakeBar { bar_index }),
        HitTarget::Object(ObjectHit::ControlRow(row)) => {
            Some(HoveredEntity::ControlRow { deck, row })
        }
        HitTarget::Object(ObjectHit::OrbitPartPill {
            lane_id,
            placement_id,
            start_step,
        }) => Some(HoveredEntity::ArrangePlacement {
            lane_id,
            placement_id,
            start_step,
        }),
        HitTarget::Object(ObjectHit::OrbitPhaseHandle { placement_id, .. }) => {
            Some(HoveredEntity::OrbitPhase { placement_id })
        }
        _ => None,
    });

    HoveredContext {
        cursor_pos: pos,
        tile,
        deck: Some(deck),
        entity,
        param,
        radial_target,
    }
}
