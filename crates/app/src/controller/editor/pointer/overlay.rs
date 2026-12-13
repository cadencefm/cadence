use super::*;

/// Overlay commands dispatched through [`App::apply`].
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

/// An action that still requires the enclosing editor's navigation or draft origin.
pub(in crate::controller::editor) enum SheetResult {
    Resolved(Reply),
    Form(crate::drafts::SheetAction),
    Source,
    Ring(RingOp),
}

impl OverlayOp {
    pub(in crate::controller::editor) fn resolve(
        self,
        stack: &mut OverlayStack,
        workspace: &mut crate::workspace::Workspace,
        playback: &Playback,
        assets: &AssetCatalogs,
        config: &cadence_core::config::UserConfig,
    ) -> Result<SheetResult> {
        Ok(SheetResult::Resolved(match self {
            Self::OpenGoMenu => Reply::Radial(
                RadialTarget::Leader(RadialLeader::Go),
                workspace.radial_origin(),
            ),
            Self::SongProperties => Reply::command(StudioCommand::SongProperties {
                row: SongPropRow::Tempo,
                edit: false,
            }),
            Self::FileHub => Reply::Hub(FileHubTarget::Tab(FileHubTab::Quick)),
            Self::Palette => Reply::Palette,
            Self::Help => Reply::command(StudioCommand::HELP),
            Self::OpenRadial {
                target,
                anchor_x,
                anchor_y,
            } => Reply::Radial(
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
                    Reply::Done
                } else {
                    return action.resolve(stack, workspace, playback, assets, config);
                }
            }
        }))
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
    ) -> Result<SheetResult> {
        let doc = playback.document();
        let project = doc.project();
        let fields = value_editor::Fields::new(playback, workspace, assets);
        let item = match self {
            Self::Ring(op) if matches!(stack.top(), Some(ActiveOverlay::Radial(_))) => {
                SheetResult::Ring(op)
            }
            Self::Ring(_) => SheetResult::Resolved(Reply::Done),
            Self::Scroll(delta) => {
                SheetResult::Resolved(stack.scroll_overlay(doc, workspace, assets, config, delta))
            }
            Self::Dismiss => SheetResult::Resolved(Reply::Dismiss),
            Self::BrowserAction(action) => SheetResult::Resolved(Reply::command(action)),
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
                        SheetResult::Source
                    } else {
                        SheetResult::Resolved(Reply::Done)
                    }
                } else {
                    stack.sheet_row(row, intent, project, assets, config, &fields)?
                }
            }
            Self::SelectField(index) => {
                if let Some(sheet) = stack.properties_mut() {
                    sheet.select_field(project, index)
                }
                SheetResult::Resolved(Reply::Done)
            }
            Self::ActivateButton(index) => stack.sheet_button(index, project),
            Self::SelectTab(tab) => SheetResult::Resolved(stack.sheet_tab(tab)),
            Self::FocusSearch => SheetResult::Resolved(stack.focus_overlay_search(assets)),
        };
        Ok(item)
    }
}

impl OverlayStack {
    fn sheet_row(
        &mut self,
        row: usize,
        intent: RowIntent,
        project: &Project,
        assets: &AssetCatalogs,
        config: &cadence_core::config::UserConfig,
        fields: &value_editor::Fields<'_>,
    ) -> Result<SheetResult> {
        use ActiveOverlay::*;
        let activate = matches!(intent, RowIntent::Click | RowIntent::Activate);
        let accept = intent == RowIntent::Activate;
        let Some(top) = self.top() else {
            return Ok(SheetResult::Resolved(Reply::Done));
        };
        let reply = match top {
            Settings => {
                let Some(target) = self.select_setting(config, row) else {
                    return Ok(SheetResult::Resolved(Reply::Done));
                };
                if activate {
                    self.settings_intent(fields, config, state::SettingsAction::Activate(target))?
                } else if intent == RowIntent::Reset {
                    self.settings_intent(fields, config, state::SettingsAction::ResetRow)?
                } else {
                    Reply::Done
                }
            }
            SongProperties(_) => {
                let sp = self.song_props_mut().context("Song properties closed")?;
                if !sp.select(row) {
                    Reply::Done
                } else if intent == RowIntent::Reset {
                    sp.row().reset(project)
                } else if activate {
                    sp.activate(project, fields)?
                } else {
                    Reply::Done
                }
            }
            _ if intent == RowIntent::Reset => Reply::Done,
            Picker(_) => {
                if self.picker_mut().is_some_and(|p| p.select_row(row)) && activate {
                    self.choose_picked(None)?
                } else {
                    Reply::Done
                }
            }
            Palette(_) => {
                let result = self
                    .palette_mut()
                    .context("Palette closed")?
                    .select(row, activate);
                self.palette_selection(result)
            }
            Browser(_) if row < assets.filtered_sample_count() => Reply::SelectSample {
                request: crate::controller::dispatch::playback::assets::SampleRequest::Select(row),
                accept,
            },
            Browser(_) => Reply::Done,
            PresetBrowser(_) | GrooveBrowser(_) => {
                if !self.select_preview_row(row) {
                    Reply::Done
                } else if accept {
                    Reply::command(BrowserAction::Load)
                } else {
                    Reply::Preview
                }
            }
            FileHub(_) => Reply::Files(file_hub::Navigation::Select {
                row,
                activate: accept,
                click: intent == RowIntent::Click,
            }),
            Card { .. } => Reply::Card(state::CardMove::To(row)),
            Properties(_) => {
                let sheet = self.properties_mut().context("Sheet closed")?;
                if sheet.select_candidate(project, row) && activate {
                    return Ok(SheetResult::Form(sheet.activate(project, false)));
                }
                Reply::Done
            }
            Radial(_) => {
                return Ok(SheetResult::Ring(if activate {
                    RingOp::Activate { index: row }
                } else {
                    RingOp::Hover { index: row }
                }))
            }
            Confirm(_) if activate => return Ok(self.sheet_button(row, project)),
            Confirm(_) | ValueInput(_) | Search { .. } | ArrangementInspect => Reply::Done,
        };
        Ok(SheetResult::Resolved(reply))
    }

    fn sheet_button(&mut self, index: usize, project: &Project) -> SheetResult {
        use ActiveOverlay::*;
        SheetResult::Resolved(match self.top() {
            Some(Confirm(_)) => [
                ConfirmVerb::Confirm,
                ConfirmVerb::Cancel,
                ConfirmVerb::SaveAndContinue,
            ]
            .get(index)
            .map_or(Reply::Done, |&v| Reply::command(Command::Confirm(v))),
            Some(Properties(_) | ValueInput(_)) if index == 1 => Reply::Dismiss,
            Some(Properties(_)) if index == 0 => {
                if let Some(sheet) = self.properties_mut() {
                    return SheetResult::Form(sheet.activate(project, true));
                }
                Reply::Done
            }
            Some(ValueInput(_)) if index == 0 => Reply::SubmitField,
            Some(FileHub(_)) if index == 0 => Reply::File(file_hub::Operation::Dialog),
            _ => Reply::Done,
        })
    }

    fn sheet_tab(&mut self, tab: usize) -> Reply {
        match self.top() {
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            }) if tab < HelpTab::ALL.len() => {
                self.select_help_tab(tab);
                Reply::Done
            }
            Some(ActiveOverlay::FileHub(_)) => {
                FileHubTab::ALL.get(tab).map_or(Reply::Done, |&tab| {
                    Reply::Files(file_hub::Navigation::Tab(tab))
                })
            }
            Some(ActiveOverlay::PresetBrowser(_)) => self
                .preset_browser_mut()
                .map_or(Reply::Done, |pb| pb.select_category(tab)),
            _ => Reply::Done,
        }
    }

    fn focus_overlay_search(&mut self, assets: &AssetCatalogs) -> Reply {
        let Some(top) = self.top() else {
            return Reply::Done;
        };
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
                    let status = picker.choice_status();
                    return Reply::Message(status);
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
        Reply::Done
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
        app.apply(crate::StudioCommand::HELP).unwrap();
        let first = app.overlay_stamp().unwrap();
        let scroll = first.respond(SheetOp::Scroll(3));
        app.apply(first.respond(SheetOp::Dismiss)).unwrap();
        app.apply(crate::StudioCommand::HELP).unwrap();
        let top = app.editor().overlays().card_scroll().unwrap();
        app.apply(scroll).unwrap();
        app.apply(ViewportOp::ScrollDeck {
            target: ViewportTarget::active(DeckKind::Arrange),
            delta_x: 0.0,
            delta_y: 3.0,
        })
        .unwrap();
        assert_eq!(app.editor().overlays().card_scroll(), Some(top));
        app.apply(app.overlay_stamp().unwrap().respond(SheetOp::Scroll(3)))
            .unwrap();
        assert!(app.editor().overlays().card_scroll().unwrap() > top);
    }

    fn reject_row(app: &mut App, row: usize) {
        let revision = app.document().revision();
        let mode = app.bindings().mode_name();
        for op in [SheetOp::SelectRow(row), SheetOp::ActivateRow(row)] {
            let outcome = app.apply(app.overlay_stamp().unwrap().respond(op)).unwrap();
            assert!(!outcome.changed && !outcome.quit);
            assert!(outcome.export.is_none() && outcome.file_dialog.is_none());
            assert_eq!(app.document().revision(), revision);
            assert_eq!(app.bindings().mode_name(), mode);
        }
    }

    #[test]
    fn a_filtered_palette_and_module_picker_reject_rows_past_the_end() {
        let mut app = demo();
        app.apply(crate::StudioCommand::OpenPalette).unwrap();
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
        app.apply(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        let rack = app.document().project().voice_racks().next().unwrap().id;
        app.apply(crate::StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.apply(crate::StudioCommand::SetRackTab(crate::RackTab::Panel))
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
        app.apply(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Export,
        )))
        .unwrap();
        let hub = app.editor().overlays().file_hub().unwrap();
        let before = hub.cursor;
        let count = hub.row_count();
        assert!(before + 1 < count);
        reject_row(&mut app, count);
        assert_eq!(app.editor().overlays().file_hub().unwrap().cursor, before);
        app.apply(app.overlay_stamp().unwrap().respond(SheetOp::SelectRow(1)))
            .unwrap();
        assert_eq!(app.editor().overlays().file_hub().unwrap().cursor, 1);
    }

    #[test]
    fn stale_preview_rows_and_categories_leave_the_preview_open_and_unchanged() {
        let mut app = demo();
        let rack = app.document().project().voice_racks().next().unwrap().id;
        app.apply(StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.apply(crate::StudioCommand::BrowsePresets(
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
        app.apply(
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
        app.apply(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        app.apply(Action::AddEffect {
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
        app.apply(crate::StudioCommand::BrowseFilterGrooves(Some(filter)))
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
        app.apply(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        app.apply(crate::StudioCommand::BrowseSamples).unwrap();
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
        app.apply(crate::StudioCommand::SongProperties {
            row: SongPropRow::Tempo,
            edit: false,
        })
        .unwrap();
        let before = app.editor().overlays().song_props().unwrap().row();
        reject_row(&mut app, SongPropRow::ALL.len());
        app.apply(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ResetRow(SongPropRow::ALL.len())),
        )
        .unwrap();
        assert_eq!(app.editor().overlays().song_props().unwrap().row(), before);
        app.apply(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();
        app.apply(crate::Action::SetTempo { bpm: 161.0 }).unwrap();
        app.apply(crate::StudioCommand::Quit).unwrap();
        app.apply(crate::Action::Undo).unwrap();
        assert!(app.bindings().confirming());
        assert!(!app.document().dirty());
        for index in [2, usize::MAX] {
            let result = app
                .apply(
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
        app.apply(crate::Action::SetTempo { bpm: 161.0 }).unwrap();
        app.apply(crate::StudioCommand::Quit).unwrap();
        let accept = app
            .overlay_stamp()
            .unwrap()
            .respond(SheetOp::ActivateButton(0));
        app.apply(crate::Action::SetTempo { bpm: 161.0 }).unwrap();
        app.apply(crate::StudioCommand::Quit).unwrap();
        assert!(!app.apply(accept).unwrap().quit);
        assert!(app.bindings().confirming());
    }

    #[test]
    fn palette_and_picker_only_dispatch_the_projection_that_received_the_click() {
        let mut app = demo();
        app.apply(crate::StudioCommand::OpenPalette).unwrap();
        let hit = app.overlay_stamp().unwrap().respond(SheetOp::ClickRow(0));
        app.press_keys(["m", "i", "x"]).unwrap();
        let visible = app.projection(&Default::default()).palette().unwrap();
        assert!(!visible.items.is_empty());
        let revision = app.document().revision();
        app.apply(hit).unwrap();
        assert_eq!(app.document().revision(), revision);
        assert_eq!(
            app.projection(&Default::default())
                .palette()
                .unwrap()
                .cursor,
            visible.cursor
        );
        app.apply(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        let rack = app.document().project().voice_racks().next().unwrap().id;
        app.apply(crate::StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.apply(crate::StudioCommand::SetRackTab(crate::RackTab::Panel))
            .unwrap();
        app.press_key("c").unwrap();
        let first = app.projection(&Default::default()).picker().unwrap();
        let hit = app.overlay_stamp().unwrap().respond(SheetOp::ClickRow(0));
        app.apply(crate::StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.apply(crate::StudioCommand::SetRackTab(crate::RackTab::Panel))
            .unwrap();
        app.press_key("c").unwrap();
        assert_eq!(
            app.projection(&Default::default()).picker().unwrap().items,
            first.items
        );
        app.apply(hit).unwrap();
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
            app.apply(StudioCommand::file_tab(FileHubTab::Quick))
                .unwrap();
            let hub = app.editor().overlays().file_hub().unwrap();
            hub.entries
                .iter()
                .position(|entry| entry.path == std::path::Path::new(order[0]))
                .unwrap()
        };
        let row = show(&mut app, paths);
        let first = app.overlay_stamp().unwrap();
        app.apply(first.respond(SheetOp::ClickRow(row))).unwrap();
        let selected = app.overlay_stamp().unwrap();
        assert!(first.same_rows(&selected));
        let label = app.editor().overlays().file_hub().unwrap().entries[row]
            .label
            .clone();
        app.press_key("Esc").unwrap();
        assert_eq!(show(&mut app, [paths[1], paths[0]]), row);
        app.apply(app.overlay_stamp().unwrap().respond(SheetOp::ClickRow(row)))
            .unwrap();
        let result = app
            .apply(selected.respond(SheetOp::ActivateRow(row)))
            .unwrap();
        assert!(!result.changed && result.file_dialog.is_none());
        let hub = app.editor().overlays().file_hub().unwrap();
        assert_eq!(hub.cursor, row);
        assert_eq!(hub.entries[row].label, label);
        assert_eq!(hub.entries[row].path, std::path::Path::new(paths[1]));
        assert!(!app.document().project().nodes.is_empty());
        app.apply(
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
        app.apply(StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.apply(crate::StudioCommand::BrowsePresets(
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
        app.apply(first.respond(SheetOp::ClickRow(other))).unwrap();
        let selected = app.overlay_stamp().unwrap();
        assert!(first.same_rows(&selected));
        app.apply(first.respond(SheetOp::BrowserAction(crate::BrowserAction::Load)))
            .unwrap();
        assert_eq!(
            app.projection(&Default::default())
                .preset_browser()
                .unwrap()
                .cursor,
            other
        );
        app.apply(Action::ReloadPresets).unwrap();
        app.apply(selected.respond(SheetOp::ActivateRow(other)))
            .unwrap();
        assert!(app
            .projection(&Default::default())
            .preset_browser()
            .is_some());
        assert_eq!(app.document().revision(), revision);
        app.apply(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        app.apply(Action::AddEffect {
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
        app.apply(crate::StudioCommand::BrowseFilterGrooves(Some(device)))
            .unwrap();
        let revision = app.document().revision();
        let selected = app.overlay_stamp().unwrap();
        app.apply(StudioCommand::DismissOverlay).unwrap();
        app.apply(StudioCommand::BrowseFilterGrooves(Some(device)))
            .unwrap();
        app.apply(selected.respond(SheetOp::ActivateRow(0)))
            .unwrap();
        assert!(app
            .projection(&Default::default())
            .groove_browser()
            .is_some());
        assert_eq!(app.document().revision(), revision);
    }
}
