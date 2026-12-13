use super::*;

/// Overlay commands dispatched through [`App::pointer_overlay`].
#[derive(Clone, Debug, PartialEq)]
pub enum OverlayOp {
    OpenGoMenu,
    SongProperties,
    FileHub,
    Palette,
    Help,
    Sheet(OverlayStamp, SheetOp),
    OpenRadial {
        target: RadialTarget,
        anchor_x: f32,
        anchor_y: f32,
    },
}

/// Sheet actions require the projection from which the hit originated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SheetOp {
    Ring(RingOp),
    Scroll(isize),
    Dismiss,
    BrowserAction(crate::BrowserAction),
    SelectRow(usize),
    ClickRow(usize),
    ActivateRow(usize),
    SelectField(usize),
    ResetRow(usize),
    SelectTab(usize),
    ActivateButton(usize),
    FocusSearch,
}

/// Petals are meaningful only in the displayed ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingOp {
    Hover { index: usize },
    ClearHover,
    Activate { index: usize },
    Bind { index: usize },
    Reset { index: usize },
    Back,
    Close,
}

impl OverlayStamp {
    pub fn respond(&self, action: SheetOp) -> OverlayOp {
        OverlayOp::Sheet(self.clone(), action)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowIntent {
    Select,
    Click,
    Activate,
    Reset,
}

/// Narrow outcome of resolving an overlay or sheet pointer operation.
pub(in crate::controller) enum OverlayOutcome {
    Done,
    Message(String),
    Dismiss,
    OpenRadial(RadialTarget, RadialOrigin),
    SongProperties(SongPropRow),
    FileHub(FileHubTarget),
    Palette,
    Help,
    BrowserAction(crate::BrowserAction),
    Card(state::CardMove),
    Settings(super::super::input::overlays::SettingsOutcome),
    SongProps(super::super::song_props::SongPropsOutcome),
    Choose(super::super::picker::ChooseOutcome),
    PalettePick(super::super::input::route::PaletteOutcome),
    SelectSample {
        request: crate::controller::dispatch::playback::assets::SampleRequest,
        accept: bool,
    },
    Preview,
    Files(file_hub::Navigation),
    File(file_hub::Operation),
    Confirm(ConfirmVerb),
    SubmitField,
    Form(crate::drafts::SheetAction),
    Source,
    Ring(RingOp),
}

impl OverlayOp {
    pub(in crate::controller) fn resolve(
        self,
        stack: &mut OverlayStack,
        workspace: &mut crate::workspace::Workspace,
        playback: &Playback,
        assets: &AssetCatalogs,
        config: &cadence_core::config::UserConfig,
    ) -> Result<OverlayOutcome> {
        Ok(match self {
            Self::OpenGoMenu => OverlayOutcome::OpenRadial(
                RadialTarget::Leader(RadialLeader::Go),
                workspace.radial_origin(),
            ),
            Self::SongProperties => OverlayOutcome::SongProperties(SongPropRow::Tempo),
            Self::FileHub => OverlayOutcome::FileHub(FileHubTarget::Tab(FileHubTab::Quick)),
            Self::Palette => OverlayOutcome::Palette,
            Self::Help => OverlayOutcome::Help,
            Self::OpenRadial {
                target,
                anchor_x,
                anchor_y,
            } => OverlayOutcome::OpenRadial(
                target,
                RadialOrigin::Pointer {
                    x: anchor_x,
                    y: anchor_y,
                },
            ),
            Self::Sheet(stamp, action) => {
                if stack
                    .stamp(
                        playback.document(),
                        assets,
                        config,
                        workspace.arrange().event,
                    )
                    .as_ref()
                    != Some(&stamp)
                {
                    OverlayOutcome::Done
                } else {
                    return action.resolve(stack, workspace, playback, assets, config);
                }
            }
        })
    }
}

impl SheetOp {
    fn resolve(
        self,
        stack: &mut OverlayStack,
        workspace: &mut crate::workspace::Workspace,
        playback: &Playback,
        assets: &AssetCatalogs,
        config: &cadence_core::config::UserConfig,
    ) -> Result<OverlayOutcome> {
        let doc = playback.document();
        let project = doc.project();
        let fields = value_editor::Fields::new(playback, workspace, assets);
        let item = match self {
            Self::Ring(op) if matches!(stack.top(), Some(ActiveOverlay::Radial(_))) => {
                OverlayOutcome::Ring(op)
            }
            Self::Ring(_) => OverlayOutcome::Done,
            Self::Scroll(delta) => stack
                .scroll_overlay(doc, workspace, assets, config, delta)
                .map_or(OverlayOutcome::Done, OverlayOutcome::Card),
            Self::Dismiss => OverlayOutcome::Dismiss,
            Self::BrowserAction(action) => OverlayOutcome::BrowserAction(action),
            Self::SelectRow(row)
            | Self::ClickRow(row)
            | Self::ActivateRow(row)
            | Self::ResetRow(row) => {
                let intent = match self {
                    Self::ClickRow(_) => RowIntent::Click,
                    Self::ActivateRow(_) => RowIntent::Activate,
                    Self::ResetRow(_) => RowIntent::Reset,
                    _ => RowIntent::Select,
                };
                if matches!(stack.top(), Some(ActiveOverlay::ArrangementInspect)) {
                    let count = workspace
                        .inspected_event(doc)
                        .map_or(0, |event| event.sources.len());
                    if intent != RowIntent::Reset
                        && workspace.select_source_row(row, count)
                        && intent != RowIntent::Select
                    {
                        OverlayOutcome::Source
                    } else {
                        OverlayOutcome::Done
                    }
                } else {
                    stack.sheet_row(row, intent, playback, assets, config, &fields)?
                }
            }
            Self::SelectField(index) => {
                if let Some(sheet) = stack.properties_mut() {
                    sheet.select_field(project, index)
                }
                OverlayOutcome::Done
            }
            Self::ActivateButton(index) => stack.sheet_button(index, playback),
            Self::SelectTab(tab) => stack.sheet_tab(tab),
            Self::FocusSearch => stack
                .focus_overlay_search(assets)
                .map_or(OverlayOutcome::Done, OverlayOutcome::Message),
        };
        Ok(item)
    }
}

impl OverlayStack {
    fn sheet_row(
        &mut self,
        row: usize,
        intent: RowIntent,
        playback: &Playback,
        assets: &AssetCatalogs,
        config: &cadence_core::config::UserConfig,
        fields: &value_editor::Fields<'_>,
    ) -> Result<OverlayOutcome> {
        use ActiveOverlay::*;
        let project = playback.document().project();
        let activate = matches!(intent, RowIntent::Click | RowIntent::Activate);
        let accept = intent == RowIntent::Activate;
        let Some(top) = self.top() else {
            return Ok(OverlayOutcome::Done);
        };
        let out = match top {
            Settings => {
                let Some(target) = self.select_setting(config, row) else {
                    return Ok(OverlayOutcome::Done);
                };
                if activate {
                    OverlayOutcome::Settings(self.settings_intent(
                        fields,
                        config,
                        state::SettingsAction::Activate(target),
                    )?)
                } else if intent == RowIntent::Reset {
                    OverlayOutcome::Settings(self.settings_intent(
                        fields,
                        config,
                        state::SettingsAction::ResetRow,
                    )?)
                } else {
                    OverlayOutcome::Done
                }
            }
            SongProperties(_) => {
                let sp = self.song_props_mut().context("Song properties closed")?;
                if !sp.select(row) {
                    OverlayOutcome::Done
                } else if intent == RowIntent::Reset {
                    OverlayOutcome::SongProps(sp.row().reset(project))
                } else if activate {
                    OverlayOutcome::SongProps(sp.activate(project, fields)?)
                } else {
                    OverlayOutcome::Done
                }
            }
            _ if intent == RowIntent::Reset => OverlayOutcome::Done,
            Picker(_) => {
                if self.picker_mut().is_some_and(|p| p.select_row(row)) && activate {
                    OverlayOutcome::Choose(self.choose_picked(None)?)
                } else {
                    OverlayOutcome::Done
                }
            }
            Palette(_) => {
                let result = self
                    .palette_mut()
                    .context("Palette closed")?
                    .select(row, activate);
                OverlayOutcome::PalettePick(self.palette_selection(result))
            }
            Browser(_) if row < assets.filtered_sample_count() => OverlayOutcome::SelectSample {
                request: crate::controller::dispatch::playback::assets::SampleRequest::Select(row),
                accept,
            },
            Browser(_) => OverlayOutcome::Done,
            PresetBrowser(_) | GrooveBrowser(_) => {
                if !self.select_preview_row(row) {
                    OverlayOutcome::Done
                } else if accept {
                    OverlayOutcome::BrowserAction(BrowserAction::Load)
                } else {
                    OverlayOutcome::Preview
                }
            }
            FileHub(_) => OverlayOutcome::Files(file_hub::Navigation::Select {
                row,
                activate: accept,
                click: intent == RowIntent::Click,
            }),
            Card { .. } => OverlayOutcome::Card(state::CardMove::To(row)),
            Properties(_) => {
                let sheet = self.properties_mut().context("Sheet closed")?;
                if sheet.select_candidate(project, row) && activate {
                    return Ok(OverlayOutcome::Form(sheet.activate(project, false)));
                }
                OverlayOutcome::Done
            }
            Radial(_) => {
                return Ok(OverlayOutcome::Ring(if activate {
                    RingOp::Activate { index: row }
                } else {
                    RingOp::Hover { index: row }
                }))
            }
            Confirm(_) if activate => return Ok(self.sheet_button(row, playback)),
            Confirm(_) | ValueInput(_) | Search { .. } | ArrangementInspect => OverlayOutcome::Done,
        };
        Ok(out)
    }

    fn sheet_button(&mut self, index: usize, playback: &Playback) -> OverlayOutcome {
        use ActiveOverlay::*;
        let project = playback.document().project();
        match self.top() {
            Some(Confirm(action)) => action
                .choices(playback.document(), playback.takes())
                .button_verb(index)
                .map_or(OverlayOutcome::Done, OverlayOutcome::Confirm),
            Some(Properties(_) | ValueInput(_)) if index == 1 => OverlayOutcome::Dismiss,
            Some(Properties(_)) if index == 0 => {
                if let Some(sheet) = self.properties_mut() {
                    return OverlayOutcome::Form(sheet.activate(project, true));
                }
                OverlayOutcome::Done
            }
            Some(ValueInput(_)) if index == 0 => OverlayOutcome::SubmitField,
            Some(FileHub(_)) => {
                file_hub::action_at(index).map_or(OverlayOutcome::Done, OverlayOutcome::File)
            }
            _ => OverlayOutcome::Done,
        }
    }

    fn sheet_tab(&mut self, tab: usize) -> OverlayOutcome {
        match self.top() {
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            }) if tab < HelpTab::ALL.len() => {
                self.select_help_tab(tab);
                OverlayOutcome::Done
            }
            Some(ActiveOverlay::FileHub(_)) => FileHubTab::ALL
                .get(tab)
                .map_or(OverlayOutcome::Done, |&tab| {
                    OverlayOutcome::Files(file_hub::Navigation::Tab(tab))
                }),
            Some(ActiveOverlay::PresetBrowser(_)) => {
                if self
                    .preset_browser_mut()
                    .is_some_and(|pb| pb.select_category(tab))
                {
                    OverlayOutcome::Preview
                } else {
                    OverlayOutcome::Done
                }
            }
            _ => OverlayOutcome::Done,
        }
    }

    fn focus_overlay_search(&mut self, assets: &AssetCatalogs) -> Option<String> {
        let top = self.top()?;
        match top {
            ActiveOverlay::Browser(_) => {
                if let Some(b) = self.browser_mut() {
                    b.input.begin_search(assets.sample_query());
                }
            }
            ActiveOverlay::PresetBrowser(_) => {
                if let Some(pb) = self.preset_browser_mut() {
                    pb.list.begin_search();
                }
            }
            ActiveOverlay::GrooveBrowser(_) => {
                if let Some(gb) = self.groove_browser_mut() {
                    gb.list.begin_search();
                }
            }
            ActiveOverlay::Picker(_) => {
                if let Some(picker) = self.picker_mut() {
                    picker.begin_search();
                    return Some(picker.choice_status());
                }
            }
            ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            } => {
                self.begin_help_search();
            }
            ActiveOverlay::FileHub(_) => {
                if let Some(hub) = self.file_hub_mut() {
                    if hub.tab.is_list_tab() {
                        hub.input.begin_search(&hub.query);
                    }
                }
            }
            ActiveOverlay::Properties(_) => {
                if let Some(sheet) = self.properties_mut() {
                    sheet.focus_search();
                }
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> App {
        App::new_in_memory(Project::demo(), "pointer-overlays.json".into()).unwrap()
    }

    #[test]
    fn a_scroll_belongs_to_the_sheet_that_received_it() {
        let mut app = demo();
        app.studio(crate::StudioCommand::HELP).unwrap();
        let first = app.overlay_stamp().unwrap();
        let scroll = first.respond(SheetOp::Scroll(3));
        app.pointer_overlay(first.respond(SheetOp::Dismiss))
            .unwrap();
        app.studio(crate::StudioCommand::HELP).unwrap();
        let top = app.editor().overlays().card_scroll().unwrap();
        app.pointer_overlay(scroll).unwrap();
        app.view(ViewportOp::ScrollDeck {
            target: ViewportTarget::active(DeckKind::Arrange),
            delta_x: 0.0,
            delta_y: 3.0,
        })
        .unwrap();
        assert_eq!(app.editor().overlays().card_scroll(), Some(top));
        app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Scroll(3)))
            .unwrap();
        assert!(app.editor().overlays().card_scroll().unwrap() > top);
    }

    fn reject_row(app: &mut App, row: usize) {
        let revision = app.document().revision();
        let mode = app.bindings().mode_name();
        for op in [SheetOp::SelectRow(row), SheetOp::ActivateRow(row)] {
            let outcome = app
                .pointer_overlay(app.overlay_stamp().unwrap().respond(op))
                .unwrap();
            assert!(!outcome.changed && !outcome.quit);
            assert!(outcome.export.is_none() && outcome.file_dialog.is_none());
            assert_eq!(app.document().revision(), revision);
            assert_eq!(app.bindings().mode_name(), mode);
        }
    }

    #[test]
    fn a_filtered_palette_and_module_picker_reject_rows_past_the_end() {
        let mut app = demo();
        app.studio(crate::StudioCommand::OpenPalette).unwrap();
        app.press_keys([crate::KeyStep::text("mix")]).unwrap();
        let palette = app.projection(&Default::default()).palette().unwrap();
        assert!(!palette.items.is_empty());
        reject_row(&mut app, palette.items.len());
        assert_eq!(
            app.projection(&Default::default())
                .palette()
                .unwrap()
                .cursor,
            palette.cursor
        );
        app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        let rack = app.document().project().voice_racks().next().unwrap().id;
        app.studio(crate::StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.studio(crate::StudioCommand::SetRackTab(crate::RackTab::Panel))
            .unwrap();
        app.press_key("c").unwrap();
        let picker = app.projection(&Default::default()).picker().unwrap();
        assert!(picker.items.len() > 1);
        reject_row(&mut app, picker.items.len());
        assert_eq!(
            app.projection(&Default::default()).picker().unwrap().cursor,
            picker.cursor
        );
    }

    #[test]
    fn stale_file_hub_rows_cannot_select_the_render_command() {
        let mut app = demo();
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Export,
        )))
        .unwrap();
        let hub = app.editor().overlays().file_hub().unwrap();
        let before = hub.cursor;
        let count = hub.row_count();
        assert!(before + 1 < count);
        reject_row(&mut app, count);
        assert_eq!(app.editor().overlays().file_hub().unwrap().cursor, before);
        app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::SelectRow(1)))
            .unwrap();
        assert_eq!(app.editor().overlays().file_hub().unwrap().cursor, 1);
    }

    #[test]
    fn stale_preview_rows_and_categories_leave_the_preview_open_and_unchanged() {
        let mut app = demo();
        let rack = app.document().project().voice_racks().next().unwrap().id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.studio(crate::StudioCommand::BrowsePresets(
            app.editor()
                .workspace()
                .active_voice_rack(app.document().project()),
        ))
        .unwrap();
        let presets = app
            .projection(&Default::default())
            .preset_browser()
            .unwrap();
        reject_row(&mut app, presets.items.len());
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::SelectTab(presets.categories.len())),
        )
        .unwrap();
        let after = app
            .projection(&Default::default())
            .preset_browser()
            .unwrap();
        assert_eq!(after.active_category, presets.active_category);
        assert_eq!(after.live_preview_name, presets.live_preview_name);
        assert_eq!(after.cursor, presets.cursor);
        app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        app.author(crate::RackOp::AddEffect {
            rack: RackRef::Rack(rack),
            kind: cadence_core::mixer::EffectKindTag::Filter,
        })
        .unwrap();
        let filter = app
            .document()
            .project()
            .rack(rack)
            .unwrap()
            .chain
            .last()
            .unwrap()
            .id;
        app.studio(crate::StudioCommand::BrowseFilterGrooves(Some(filter)))
            .unwrap();
        let grooves = app
            .projection(&Default::default())
            .groove_browser()
            .unwrap();
        reject_row(&mut app, grooves.items.len());
        let after = app
            .projection(&Default::default())
            .groove_browser()
            .unwrap();
        assert_eq!(after.cursor, grooves.cursor);
        assert_eq!(after.live_preview_name, grooves.live_preview_name);
        app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        app.studio(crate::StudioCommand::BrowseSamples).unwrap();
        let count = app.assets().filtered_sample_count();
        let cursor = app.assets().sample_cursor();
        reject_row(&mut app, count);
        assert!(app
            .projection(&Default::default())
            .sample_browser()
            .is_some());
        assert_eq!(app.assets().sample_cursor(), cursor);
        assert!(!app.browser_accept_pending());
    }

    #[test]
    fn invalid_reset_and_confirmation_hits_do_not_change_the_active_overlay() {
        let mut app = demo();
        app.studio(crate::StudioCommand::SongProperties {
            row: SongPropRow::Tempo,
            edit: false,
        })
        .unwrap();
        let before = app.editor().overlays().song_props().unwrap().row();
        reject_row(&mut app, SongPropRow::ALL.len());
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ResetRow(SongPropRow::ALL.len())),
        )
        .unwrap();
        assert_eq!(app.editor().overlays().song_props().unwrap().row(), before);
        app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();
        app.author(crate::ScoreEdit::SetTempo { bpm: 161.0 })
            .unwrap();
        app.studio(crate::StudioCommand::Quit).unwrap();
        app.author(crate::HistoryStep::Undo).unwrap();
        assert!(app.bindings().confirming());
        assert!(!app.document().dirty());
        for index in [2, usize::MAX] {
            let result = app
                .pointer_overlay(
                    app.overlay_stamp()
                        .unwrap()
                        .respond(SheetOp::ActivateButton(index)),
                )
                .unwrap();
            assert!(!result.quit && result.file_dialog.is_none());
            assert!(app.bindings().confirming());
        }
    }

    #[test]
    fn a_confirmation_cannot_authorize_an_identical_replacement() {
        let mut app = demo();
        app.author(crate::ScoreEdit::SetTempo { bpm: 161.0 })
            .unwrap();
        app.studio(crate::StudioCommand::Quit).unwrap();
        let accept = app
            .overlay_stamp()
            .unwrap()
            .respond(SheetOp::ActivateButton(0));
        app.author(crate::ScoreEdit::SetTempo { bpm: 161.0 })
            .unwrap();
        app.studio(crate::StudioCommand::Quit).unwrap();
        assert!(!app.pointer_overlay(accept).unwrap().quit);
        assert!(app.bindings().confirming());
    }

    #[test]
    fn palette_and_picker_only_dispatch_the_projection_that_received_the_click() {
        let mut app = demo();
        app.studio(crate::StudioCommand::OpenPalette).unwrap();
        let hit = app.overlay_stamp().unwrap().respond(SheetOp::ClickRow(0));
        app.press_keys(["m", "i", "x"]).unwrap();
        let visible = app.projection(&Default::default()).palette().unwrap();
        assert!(!visible.items.is_empty());
        let revision = app.document().revision();
        app.pointer_overlay(hit).unwrap();
        assert_eq!(app.document().revision(), revision);
        assert_eq!(
            app.projection(&Default::default())
                .palette()
                .unwrap()
                .cursor,
            visible.cursor
        );
        app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        let rack = app.document().project().voice_racks().next().unwrap().id;
        app.studio(crate::StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.studio(crate::StudioCommand::SetRackTab(crate::RackTab::Panel))
            .unwrap();
        app.press_key("c").unwrap();
        let first = app.projection(&Default::default()).picker().unwrap();
        let hit = app.overlay_stamp().unwrap().respond(SheetOp::ClickRow(0));
        app.studio(crate::StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.studio(crate::StudioCommand::SetRackTab(crate::RackTab::Panel))
            .unwrap();
        app.press_key("c").unwrap();
        assert_eq!(
            app.projection(&Default::default()).picker().unwrap().items,
            first.items
        );
        app.pointer_overlay(hit).unwrap();
        assert_eq!(
            app.projection(&Default::default()).picker().unwrap().items,
            first.items
        );
        assert_eq!(app.document().revision(), revision);
    }

    #[test]
    fn identical_file_labels_do_not_authorize_a_reordered_path() {
        let io = std::sync::Arc::new(crate::MemoryHostIo::new("/virtual"));
        let paths = [
            "/virtual/left/session/song.json",
            "/virtual/right/session/song.json",
        ];
        for path in paths {
            io.insert_document(path, Project::empty(), LiveFlags::default());
        }
        let mut app =
            App::new_with_host_io(Project::demo(), "/virtual/current.json".into(), io).unwrap();
        let show = |app: &mut App, order: [&str; 2]| {
            app.apply_config(cadence_core::config::UserConfig {
                recent_projects: order.into_iter().map(Into::into).collect(),
                ..app.config().clone()
            })
            .unwrap();
            app.studio(StudioCommand::file_tab(FileHubTab::Quick))
                .unwrap();
            let hub = app.editor().overlays().file_hub().unwrap();
            hub.entries
                .iter()
                .position(|entry| entry.path == std::path::Path::new(order[0]))
                .unwrap()
        };
        let row = show(&mut app, paths);
        let first = app.overlay_stamp().unwrap();
        app.pointer_overlay(first.respond(SheetOp::ClickRow(row)))
            .unwrap();
        let selected = app.overlay_stamp().unwrap();
        assert!(first.same_rows(&selected));
        let label = app.editor().overlays().file_hub().unwrap().entries[row]
            .label
            .clone();
        app.press_key("Esc").unwrap();
        assert_eq!(show(&mut app, [paths[1], paths[0]]), row);
        app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::ClickRow(row)))
            .unwrap();
        let result = app
            .pointer_overlay(selected.respond(SheetOp::ActivateRow(row)))
            .unwrap();
        assert!(!result.changed && result.file_dialog.is_none());
        let hub = app.editor().overlays().file_hub().unwrap();
        assert_eq!(hub.cursor, row);
        assert_eq!(hub.entries[row].label, label);
        assert_eq!(hub.entries[row].path, std::path::Path::new(paths[1]));
        assert!(!app.document().project().nodes.is_empty());
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ActivateRow(row)),
        )
        .unwrap();
        assert!(app.document().project().nodes.is_empty());
        assert!(app.editor().overlays().file_hub().is_none());
    }

    #[test]
    fn preview_load_belongs_to_the_displayed_selection_and_activation_to_the_ordered_list() {
        let io = std::sync::Arc::new(MemoryHostIo::new("/studio"));
        use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog};
        io.set_filter_grooves(
            FilterGrooveCatalog::from_grooves(vec![
                FilterEnvPreset::neutral(0),
                FilterEnvPreset::neutral(1),
            ])
            .unwrap(),
        );
        let mut app =
            App::new_with_host_io(Project::demo(), "/studio/pointer-overlays.json".into(), io)
                .unwrap();
        let rack = app.document().project().voice_racks().next().unwrap().id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.studio(crate::StudioCommand::BrowsePresets(
            app.editor()
                .workspace()
                .active_voice_rack(app.document().project()),
        ))
        .unwrap();
        let revision = app.document().revision();
        let first = app.overlay_stamp().unwrap();
        let other = usize::from(
            app.projection(&Default::default())
                .preset_browser()
                .unwrap()
                .cursor
                == 0,
        );
        app.pointer_overlay(first.respond(SheetOp::ClickRow(other)))
            .unwrap();
        let selected = app.overlay_stamp().unwrap();
        assert!(first.same_rows(&selected));
        app.pointer_overlay(first.respond(SheetOp::BrowserAction(crate::BrowserAction::Load)))
            .unwrap();
        assert_eq!(
            app.projection(&Default::default())
                .preset_browser()
                .unwrap()
                .cursor,
            other
        );
        app.session(crate::SessionOp::ReloadPresets).unwrap();
        app.pointer_overlay(selected.respond(SheetOp::ActivateRow(other)))
            .unwrap();
        assert!(app
            .projection(&Default::default())
            .preset_browser()
            .is_some());
        assert_eq!(app.document().revision(), revision);
        app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        app.author(crate::RackOp::AddEffect {
            rack: RackRef::Rack(rack),
            kind: cadence_core::mixer::EffectKindTag::Filter,
        })
        .unwrap();
        let device = app
            .document()
            .project()
            .rack(rack)
            .unwrap()
            .chain
            .last()
            .unwrap()
            .id;
        app.studio(crate::StudioCommand::BrowseFilterGrooves(Some(device)))
            .unwrap();
        let revision = app.document().revision();
        let selected = app.overlay_stamp().unwrap();
        app.studio(StudioCommand::DismissOverlay).unwrap();
        app.studio(StudioCommand::BrowseFilterGrooves(Some(device)))
            .unwrap();
        app.pointer_overlay(selected.respond(SheetOp::ActivateRow(0)))
            .unwrap();
        assert!(app
            .projection(&Default::default())
            .groove_browser()
            .is_some());
        assert_eq!(app.document().revision(), revision);
    }

    #[test]
    fn confirmation_and_file_hub_project_matching_buttons_hints_and_pointer_activation() {
        use cadence_core::runtime::AudioSnapshot;
        let io = std::sync::Arc::new(MemoryHostIo::new("/virtual"));
        let save_path = std::path::PathBuf::from("/virtual/song.json");
        let mut app = App::new_with_host_io(
            Project::demo(),
            save_path.clone(),
            std::sync::Arc::clone(&io) as std::sync::Arc<dyn HostIo>,
        )
        .unwrap();
        // Open at a known path so Save & Quit writes directly without opening Save As.
        app.session(crate::SessionOp::Save {
            path: save_path.clone(),
        })
        .unwrap();
        assert!(!app.document().dirty());

        // 1. 3-button dirty Quit confirm: [Save & Quit, Discard & Quit, Cancel].
        app.author(crate::ScoreEdit::SetTempo { bpm: 138.0 })
            .unwrap();
        assert!(app.document().dirty());
        app.studio(StudioCommand::Quit).unwrap();
        let confirm_hints = app.commands().hints();
        let Some(crate::view::OverlayView::Confirm { buttons, .. }) =
            app.frame_view(&AudioSnapshot::default(), "").overlay
        else {
            panic!("expected 3-button Confirm overlay");
        };
        let labels: Vec<&str> = buttons.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels, vec!["Save & Quit", "Discard & Quit", "Cancel"]);
        assert_eq!(confirm_hints.len(), buttons.len());
        for (button, (hint_key, hint_label)) in buttons.iter().zip(&confirm_hints) {
            assert_eq!(button.label.to_lowercase(), *hint_label);
            assert!(
                button.shortcut.starts_with(hint_key),
                "button `{}` shortcut `{}` must match binding hint `{hint_key}`",
                button.label,
                button.shortcut
            );
        }

        // Index 2 cancels cleanly without quitting or saving.
        let cancel = app
            .pointer_overlay(
                app.overlay_stamp()
                    .unwrap()
                    .respond(SheetOp::ActivateButton(2)),
            )
            .unwrap();
        assert!(!cancel.quit);
        assert!(!app.bindings().confirming());
        assert!(app.document().dirty());

        // Index 1 discards and quits without writing the updated tempo to disk.
        app.studio(StudioCommand::Quit).unwrap();
        let discard = app
            .pointer_overlay(
                app.overlay_stamp()
                    .unwrap()
                    .respond(SheetOp::ActivateButton(1)),
            )
            .unwrap();
        assert!(discard.quit);
        assert!(app.document().dirty());
        assert_ne!(io.saved_document(&save_path).unwrap().0.bpm.as_f64(), 138.0);

        // Index 0 saves the updated tempo and quits.
        app.studio(StudioCommand::Quit).unwrap();
        let save_and_quit = app
            .pointer_overlay(
                app.overlay_stamp()
                    .unwrap()
                    .respond(SheetOp::ActivateButton(0)),
            )
            .unwrap();
        assert!(save_and_quit.quit);
        assert!(!app.document().dirty());
        assert_eq!(io.saved_document(&save_path).unwrap().0.bpm.as_f64(), 138.0);

        // 2. 2-button non-save Delete Node confirm: [Delete, Cancel].
        let target_node = app.document().project().nodes[0].id;
        app.studio(StudioCommand::DeleteEntity(EntityRef::Node(target_node)))
            .unwrap();
        let del_hints = app.commands().hints();
        let Some(crate::view::OverlayView::Confirm { buttons, .. }) =
            app.frame_view(&AudioSnapshot::default(), "").overlay
        else {
            panic!("expected 2-button Confirm overlay");
        };
        let del_labels: Vec<&str> = buttons.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(del_labels, vec!["Delete", "Cancel"]);
        assert_eq!(del_hints.len(), buttons.len());
        for (button, (hint_key, hint_label)) in buttons.iter().zip(&del_hints) {
            assert_eq!(button.label.to_lowercase(), *hint_label);
            assert!(
                button.shortcut.starts_with(hint_key),
                "button `{}` shortcut `{}` must match binding hint `{hint_key}`",
                button.label,
                button.shortcut
            );
        }
        // Out-of-range button index is ignored while 1 cancels and 0 confirms.
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ActivateButton(2)),
        )
        .unwrap();
        assert!(app.bindings().confirming());
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ActivateButton(1)),
        )
        .unwrap();
        assert!(!app.bindings().confirming());
        assert!(app.document().project().node(target_node).is_some());

        app.studio(StudioCommand::DeleteEntity(EntityRef::Node(target_node)))
            .unwrap();
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ActivateButton(0)),
        )
        .unwrap();
        assert!(app.document().project().node(target_node).is_none());

        // 3. File Hub projects matching actions, binding-derived shortcuts, hints, and ActivateButton(0).
        app.studio(StudioCommand::file_tab(FileHubTab::Quick))
            .unwrap();
        let Some(crate::view::OverlayView::FileHub(hub)) =
            app.frame_view(&AudioSnapshot::default(), "").overlay
        else {
            panic!("expected FileHub overlay");
        };
        assert_eq!(hub.actions.len(), 1);
        assert_eq!(hub.actions[0].label, "Native Finder");
        assert_eq!(hub.actions[0].compact_label, Some("Finder"));
        assert!(!hub.actions[0].shortcut.is_empty());
        assert!(
            hub.hints
                .iter()
                .any(|(key, label)| key == &hub.actions[0].shortcut
                    && label.eq_ignore_ascii_case("finder")),
            "FileHub hints {:?} must match action shortcut `{}`",
            hub.hints,
            hub.actions[0].shortcut
        );
        let dialog_out = app
            .pointer_overlay(
                app.overlay_stamp()
                    .unwrap()
                    .respond(SheetOp::ActivateButton(0)),
            )
            .unwrap();
        let req = dialog_out
            .file_dialog
            .expect("ActivateButton(0) opens Native Finder");
        assert_eq!(req.description(), &FileDialogKind::OpenProject);
        app.session(req.complete(None)).unwrap();

        let ignored = app
            .pointer_overlay(
                app.overlay_stamp()
                    .unwrap()
                    .respond(SheetOp::ActivateButton(1)),
            )
            .unwrap();
        assert!(ignored.file_dialog.is_none());
        assert!(app.editor().overlays().file_hub().is_some());
    }
}
