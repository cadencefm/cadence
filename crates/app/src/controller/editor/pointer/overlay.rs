use super::*;

/// Overlay commands dispatched through [`App::apply_pointer_op`].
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

impl RingOp {
    fn dispatch(self, app: &mut App) -> Result<Outcome> {
        if !matches!(app.overlays().top(), Some(ActiveOverlay::Radial(_))) {
            return Ok(Outcome::default());
        }
        match self {
            Self::Hover { index } => {
                app.radial_hover_petal(index);
                Ok(Outcome::default())
            }
            Self::ClearHover => {
                app.radial_clear_hover();
                Ok(Outcome::default())
            }
            Self::Activate { index } => app.activate_radial_petal(index),
            Self::Bind { index } => app.radial_open_petal_bind(index),
            Self::Reset { index } => app.radial_reset_petal_param(index),
            Self::Back => {
                app.radial_pop_or_close();
                Ok(Outcome::default())
            }
            Self::Close => {
                app.close_radial();
                Ok(Outcome::default())
            }
        }
    }
}

impl App {
    /// A marking gesture starts before its first menu frame. Return the
    /// identity of the ring that accepted the press with the opening outcome.
    pub fn begin_pointer_radial(
        &mut self,
        target: RadialTarget,
        [anchor_x, anchor_y]: [f32; 2],
    ) -> Result<(Outcome, OverlayStamp)> {
        let out = self.apply_pointer_op(OverlayOp::OpenRadial {
            target,
            anchor_x,
            anchor_y,
        })?;
        let stamp = self.overlay_stamp().context("Radial menu did not open")?;
        Ok((out, stamp))
    }
}

impl OverlayStamp {
    pub fn respond(&self, action: SheetOp) -> OverlayOp {
        OverlayOp::Sheet(self.clone(), action)
    }
}

impl OverlayOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::OpenGoMenu => {
                app.open_leader_radial(crate::RadialLeader::Go);
                Ok(Outcome::default())
            }
            Self::SongProperties => app.apply(StudioCommand::SongProperties {
                row: SongPropRow::Tempo,
                edit: false,
            }),
            Self::FileHub => app.apply(FileHubTarget::Tab(FileHubTab::Quick)),
            Self::Palette => app.apply(StudioCommand::OpenPalette),
            Self::Help => app.apply(StudioCommand::HELP),
            Self::Sheet(stamp, action) => {
                if app.overlay_stamp().as_ref() != Some(&stamp) {
                    return Ok(Outcome::default());
                }
                action.dispatch(app)
            }
            Self::OpenRadial {
                target,
                anchor_x,
                anchor_y,
            } => {
                app.open_radial(
                    target,
                    RadialOrigin::Pointer {
                        x: anchor_x,
                        y: anchor_y,
                    },
                );
                Ok(Outcome::default())
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowIntent {
    Select,
    Click,
    Activate,
}

impl SheetOp {
    fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::Ring(action) => action.dispatch(app),
            Self::Scroll(delta) => {
                app.scroll_overlay(delta);
                Ok(Outcome::default())
            }
            Self::Dismiss => app.dismiss_active_overlay(),
            Self::BrowserAction(action) => app.activate_browser_action(action),
            Self::SelectRow(row) => Self::select_overlay_row(app, row, RowIntent::Select),
            Self::ClickRow(row) => Self::select_overlay_row(app, row, RowIntent::Click),
            Self::ActivateRow(row) => Self::select_overlay_row(app, row, RowIntent::Activate),
            Self::SelectField(field_index) => {
                if let Some(sheet) = app.editor.overlays.properties_mut() {
                    sheet.select_field(app.playback.project(), field_index);
                }
                Ok(Outcome::default())
            }
            Self::ResetRow(row) => Self::reset_overlay_row(app, row),
            Self::SelectTab(tab) => Self::select_overlay_tab(app, tab),
            Self::ActivateButton(index) => Self::activate_overlay_button(app, index),
            Self::FocusSearch => Self::focus_overlay_search(app),
        }
    }

    fn select_overlay_row(app: &mut App, row: usize, intent: RowIntent) -> Result<Outcome> {
        let activate = intent != RowIntent::Select;
        let accept_preview = intent == RowIntent::Activate;
        let Some(top) = app.overlays().top() else {
            return Ok(Outcome::default());
        };
        match top {
            ActiveOverlay::Picker(_) => {
                if !app
                    .editor
                    .overlays
                    .picker_mut()
                    .is_some_and(|picker| picker.select_row(row))
                {
                    return Ok(Outcome::default());
                }
                if activate {
                    app.choose_picked(None)
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Palette(_) => app.select_palette_row(row, activate),
            ActiveOverlay::Browser(_) => app.select_browser_row(row, accept_preview),
            ActiveOverlay::PresetBrowser(_) | ActiveOverlay::GrooveBrowser(_) => {
                if !app.editor.overlays.select_preview_row(row) {
                    return Ok(Outcome::default());
                }
                if accept_preview {
                    app.activate_browser_action(crate::BrowserAction::Load)
                } else {
                    app.preview_browser_selection()
                }
            }
            ActiveOverlay::Settings => {
                let Some(target) = app
                    .editor
                    .overlays
                    .select_setting(app.hardware.config(), row)
                else {
                    return Ok(Outcome::default());
                };
                if activate {
                    app.activate_settings_row(target)
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::SongProperties(_) => {
                let Some(&property) = SongPropRow::ALL.get(row) else {
                    return Ok(Outcome::default());
                };
                if let Some(sp) = app.editor.overlays.song_props_mut() {
                    sp.cursor = row;
                }
                if activate {
                    app.activate_song_property(property)
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::FileHub(current) => {
                let preview = app.file_row_preview(current, row);
                let Some(selected) = app.editor.overlays.select_file_hub_row(row, preview) else {
                    return Ok(Outcome::default());
                };
                if accept_preview || (activate && selected == crate::file_hub::HubRow::Command) {
                    app.handle_file_hub(KeyEvent::new(
                        crate::commands::dialog::ACCEPT,
                        KeyModifiers::NONE,
                    ))
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Card { .. } => {
                app.navigate_card(crate::state::CardMove::To(row));
                Ok(Outcome::default())
            }
            ActiveOverlay::ArrangementInspect => {
                let count = app
                    .arrangement_inspection()
                    .map_or(0, |view| view.sources.len());
                if app.editor.workspace.select_source_row(row, count) && activate {
                    return app
                        .run_provenance_action(crate::commands::dialog::ProvenanceAction::Source);
                }
                Ok(Outcome::default())
            }
            ActiveOverlay::Properties(_) => {
                let selected = app
                    .editor
                    .overlays
                    .properties_mut()
                    .is_some_and(|sheet| sheet.select_candidate(app.playback.project(), row));
                if selected && activate {
                    app.handle_property_sheet(KeyEvent::new(
                        crate::commands::dialog::ACCEPT,
                        KeyModifiers::NONE,
                    ))
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Radial(_) => {
                app.radial_hover_petal(row);
                if activate {
                    app.activate_radial_petal(row)
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Confirm(_) => {
                if activate {
                    Self::activate_overlay_button(app, row)
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::ValueInput(_) | ActiveOverlay::Search { .. } => Ok(Outcome::default()),
        }
    }

    fn reset_overlay_row(app: &mut App, row: usize) -> Result<Outcome> {
        let Some(top) = app.overlays().top() else {
            return Ok(Outcome::default());
        };
        match top {
            ActiveOverlay::Settings => {
                let Some(target) = app
                    .editor
                    .overlays
                    .select_setting(app.hardware.config(), row)
                else {
                    return Ok(Outcome::default());
                };
                if matches!(target, crate::SettingsRowTarget::Core(_)) {
                    app.reset_focused_setting()
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::SongProperties(_) => {
                if row >= SongPropRow::ALL.len() {
                    return Ok(Outcome::default());
                }
                if let Some(sp) = app.editor.overlays.song_props_mut() {
                    sp.cursor = row;
                }
                app.reset_song_property()
            }
            _ => Ok(Outcome::default()),
        }
    }

    fn focus_overlay_search(app: &mut App) -> Result<Outcome> {
        let Some(top) = app.overlays().top() else {
            return Ok(Outcome::default());
        };
        match top {
            ActiveOverlay::Browser(_) => {
                if let Some(b) = app.editor.overlays.browser_mut() {
                    b.input.begin_search(app.assets.sample_query());
                }
            }
            ActiveOverlay::PresetBrowser(_) => {
                if let Some(pb) = app.editor.overlays.preset_browser_mut() {
                    pb.list.begin_search();
                }
            }
            ActiveOverlay::GrooveBrowser(_) => {
                if let Some(gb) = app.editor.overlays.groove_browser_mut() {
                    gb.list.begin_search();
                }
            }
            ActiveOverlay::Picker(_) => {
                if let Some(picker) = app.editor.overlays.picker_mut() {
                    picker.begin_search();
                    let status = picker.choice_status();
                    app.set_status(status);
                }
            }
            ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            } => {
                app.editor.overlays.begin_help_search();
            }
            ActiveOverlay::FileHub(_) => {
                if let Some(hub) = app.editor.overlays.file_hub_mut() {
                    if hub.tab.is_list_tab() {
                        hub.input.begin_search(&hub.query);
                    }
                }
            }
            ActiveOverlay::Properties(_) => {
                if let Some(sheet) = app.editor.overlays.properties_mut() {
                    sheet.focus_search();
                }
            }
            _ => {}
        }
        Ok(Outcome::default())
    }

    fn activate_overlay_button(app: &mut App, index: usize) -> Result<Outcome> {
        match app.overlays().top() {
            Some(ActiveOverlay::Confirm(_)) => {
                use crate::commands::ConfirmVerb;
                match index {
                    0 => app.respond_confirm(ConfirmVerb::Confirm),
                    1 => app.respond_confirm(ConfirmVerb::Cancel),
                    2 => app.respond_confirm(ConfirmVerb::SaveAndContinue),
                    _ => Ok(Outcome::default()),
                }
            }
            Some(ActiveOverlay::Properties(sheet)) if index < 2 => {
                if index == 0 {
                    let modifiers = if sheet.is_chooser() {
                        KeyModifiers::NONE
                    } else {
                        KeyModifiers::CONTROL
                    };
                    app.handle_property_sheet(KeyEvent::new(KeyCode::Enter, modifiers))
                } else {
                    app.dismiss_active_overlay()
                }
            }
            Some(ActiveOverlay::ValueInput(_)) if index < 2 => {
                if index == 0 {
                    app.handle_value_input(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                } else {
                    app.dismiss_active_overlay()
                }
            }
            Some(ActiveOverlay::FileHub(_)) if index == 0 => app.request_file_hub_dialog(),
            _ => Ok(Outcome::default()),
        }
    }

    fn select_overlay_tab(app: &mut App, tab: usize) -> Result<Outcome> {
        match app.overlays().top() {
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            }) => {
                if tab < HelpTab::ALL.len() {
                    app.editor.overlays.select_help_tab(tab);
                }
                Ok(Outcome::default())
            }
            Some(ActiveOverlay::FileHub(_)) => {
                if let Some(&target_tab) = FileHubTab::ALL.get(tab) {
                    if let Some(mut hub) = app.editor.overlays.take_file_hub() {
                        app.switch_file_hub_tab(&mut hub, target_tab);
                        app.open_sheet_overlay(ActiveOverlay::FileHub(hub));
                    }
                }
                Ok(Outcome::default())
            }
            Some(ActiveOverlay::PresetBrowser(_)) => {
                if tab >= preset_browser::PRESET_CATEGORIES.len() {
                    return Ok(Outcome::default());
                }
                if let Some(pb) = app.editor.overlays.preset_browser_mut() {
                    pb.category_idx = tab;
                    pb.list.cursor = 0;
                    pb.clamp_cursor();
                }
                app.preview_browser_selection()
            }
            _ => Ok(Outcome::default()),
        }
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
        app.apply_pointer_op(first.respond(SheetOp::Dismiss))
            .unwrap();
        app.apply(crate::StudioCommand::HELP).unwrap();
        let top = app.overlays().card_scroll().unwrap();
        app.apply_pointer_op(scroll).unwrap();
        app.apply_pointer_op(ViewportOp::ScrollDeck {
            target: ViewportTarget::active(DeckKind::Arrange),
            delta_x: 0.0,
            delta_y: 3.0,
        })
        .unwrap();
        assert_eq!(app.overlays().card_scroll(), Some(top));
        app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Scroll(3)))
            .unwrap();
        assert!(app.overlays().card_scroll().unwrap() > top);
    }

    fn reject_row(app: &mut App, row: usize) {
        let revision = app.revision();
        let mode = app.mode_name();
        for op in [SheetOp::SelectRow(row), SheetOp::ActivateRow(row)] {
            let outcome = app
                .apply_pointer_op(app.overlay_stamp().unwrap().respond(op))
                .unwrap();
            assert!(!outcome.changed && !outcome.quit);
            assert!(outcome.export.is_none() && outcome.file_dialog.is_none());
            assert_eq!(app.revision(), revision);
            assert_eq!(app.mode_name(), mode);
        }
    }

    #[test]
    fn a_filtered_palette_and_module_picker_reject_rows_past_the_end() {
        let mut app = demo();
        app.apply(crate::StudioCommand::OpenPalette).unwrap();
        app.type_text("mix").unwrap();
        let palette = app.palette_view().unwrap();
        assert!(!palette.items.is_empty());
        reject_row(&mut app, palette.items.len());
        assert_eq!(app.palette_view().unwrap().cursor, palette.cursor);
        app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        let rack = app.project().voice_racks().next().unwrap().id;
        app.open_rack_add_module_picker(rack).unwrap();
        let picker = app.picker_view().unwrap();
        assert!(picker.items.len() > 1);
        reject_row(&mut app, picker.items.len());
        assert_eq!(app.picker_view().unwrap().cursor, picker.cursor);
    }

    #[test]
    fn stale_file_hub_rows_cannot_select_the_render_command() {
        let mut app = demo();
        app.apply(crate::FileHubTarget::Tab(FileHubTab::Export))
            .unwrap();
        let hub = app.overlays().file_hub().unwrap();
        let before = hub.cursor;
        let count = hub.row_count();
        assert!(before + 1 < count);
        reject_row(&mut app, count);
        assert_eq!(app.overlays().file_hub().unwrap().cursor, before);
        app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::SelectRow(1)))
            .unwrap();
        assert_eq!(app.overlays().file_hub().unwrap().cursor, 1);
    }

    #[test]
    fn stale_preview_rows_and_categories_leave_the_preview_open_and_unchanged() {
        let mut app = demo();
        let rack = app.project().voice_racks().next().unwrap().id;
        app.apply(StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.apply(crate::StudioCommand::browse_presets(&app))
            .unwrap();
        let presets = app.preset_browser_view().unwrap();
        reject_row(&mut app, presets.items.len());
        app.apply_pointer_op(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::SelectTab(presets.categories.len())),
        )
        .unwrap();
        let after = app.preset_browser_view().unwrap();
        assert_eq!(after.active_category, presets.active_category);
        assert_eq!(after.live_preview_name, presets.live_preview_name);
        assert_eq!(after.cursor, presets.cursor);
        app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        app.apply(Action::AddEffect {
            rack: RackRef::Rack(rack),
            kind: cadence_core::mixer::EffectKindTag::Filter,
        })
        .unwrap();
        let filter = app.rack(rack).unwrap().chain.last().unwrap().id;
        app.apply(crate::StudioCommand::BrowseFilterGrooves(Some(filter)))
            .unwrap();
        let grooves = app.groove_browser_view().unwrap();
        reject_row(&mut app, grooves.items.len());
        let after = app.groove_browser_view().unwrap();
        assert_eq!(after.cursor, grooves.cursor);
        assert_eq!(after.live_preview_name, grooves.live_preview_name);
        app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        app.browse_samples().unwrap();
        let count = app.assets.filtered_sample_count();
        let cursor = app.assets.sample_cursor();
        reject_row(&mut app, count);
        assert!(app.is_sample_browser());
        assert_eq!(app.assets.sample_cursor(), cursor);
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
        let before = app.overlays().song_props().unwrap().cursor;
        reject_row(&mut app, SongPropRow::ALL.len());
        app.apply_pointer_op(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ResetRow(SongPropRow::ALL.len())),
        )
        .unwrap();
        assert_eq!(app.overlays().song_props().unwrap().cursor, before);
        app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();
        app.editor.overlays.open_confirm(ConfirmAction::Quit);
        for index in [2, usize::MAX] {
            let result = app
                .apply_pointer_op(
                    app.overlay_stamp()
                        .unwrap()
                        .respond(SheetOp::ActivateButton(index)),
                )
                .unwrap();
            assert!(!result.quit && result.file_dialog.is_none());
            assert!(app.in_confirm_mode());
        }
    }

    #[test]
    fn a_confirmation_cannot_authorize_an_identical_replacement() {
        let mut app = demo();
        app.editor.overlays.open_confirm(ConfirmAction::Quit);
        let accept = app
            .overlay_stamp()
            .unwrap()
            .respond(SheetOp::ActivateButton(0));
        app.editor.overlays.open_confirm(ConfirmAction::Quit);
        assert!(!app.apply_pointer_op(accept).unwrap().quit);
        assert!(app.in_confirm_mode());
    }

    #[test]
    fn palette_and_picker_only_dispatch_the_projection_that_received_the_click() {
        let mut app = demo();
        app.apply(crate::StudioCommand::OpenPalette).unwrap();
        let hit = app.overlay_stamp().unwrap().respond(SheetOp::ClickRow(0));
        app.press_keys(["m", "i", "x"]).unwrap();
        let visible = app.palette_view().unwrap();
        assert!(!visible.items.is_empty());
        let revision = app.revision();
        app.apply_pointer_op(hit).unwrap();
        assert_eq!(app.revision(), revision);
        assert_eq!(app.palette_view().unwrap().cursor, visible.cursor);
        app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        let rack = app.project().voice_racks().next().unwrap().id;
        app.open_rack_add_module_picker(rack).unwrap();
        let first = app.picker_view().unwrap();
        let hit = app.overlay_stamp().unwrap().respond(SheetOp::ClickRow(0));
        app.open_rack_add_module_picker(rack).unwrap();
        assert_eq!(app.picker_view().unwrap().items, first.items);
        app.apply_pointer_op(hit).unwrap();
        assert_eq!(app.picker_view().unwrap().items, first.items);
        assert_eq!(app.revision(), revision);
    }

    #[test]
    fn identical_file_labels_do_not_authorize_a_reordered_path() {
        let io = std::sync::Arc::new(crate::MemoryHostIo::new("/virtual"));
        let paths = ["/virtual/left/song.json", "/virtual/right/song.json"];
        for path in paths {
            io.insert_document(path, Project::empty(), LiveFlags::default());
        }
        let mut app =
            App::new_with_host_io(Project::demo(), "/virtual/current.json".into(), io).unwrap();
        app.apply(crate::FileHubTarget::Tab(FileHubTab::Browse))
            .unwrap();
        let hub = app.editor.overlays.file_hub_mut().unwrap();
        hub.entries = paths
            .map(|path| crate::file_hub::FileHubEntry {
                section: "PROJECT",
                kind: crate::FileEntryKind::Project,
                label: "song.json".into(),
                detail: String::new(),
                path: path.into(),
                preset_id: None,
            })
            .into();
        hub.cursor = 1;
        let first = app.overlay_stamp().unwrap();
        app.apply_pointer_op(first.respond(SheetOp::ClickRow(0)))
            .unwrap();
        assert_eq!(app.overlays().file_hub().unwrap().cursor, 0);
        let selected = app.overlay_stamp().unwrap();
        assert!(first.same_rows(&selected));
        let hub = app.editor.overlays.file_hub_mut().unwrap();
        hub.entries.swap(0, 1);
        let result = app
            .apply_pointer_op(selected.respond(SheetOp::ActivateRow(0)))
            .unwrap();
        assert!(!result.changed && result.file_dialog.is_none());
        let hub = app.overlays().file_hub().unwrap();
        assert_eq!(hub.cursor, 0);
        assert_eq!(hub.entries[hub.cursor].path, std::path::Path::new(paths[1]));
        assert!(!app.project().nodes.is_empty());
        let current = app.overlay_stamp().unwrap();
        app.apply_pointer_op(current.respond(SheetOp::ActivateRow(0)))
            .unwrap();
        assert!(app.project().nodes.is_empty());
        assert!(app.overlays().file_hub().is_none());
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
        let rack = app.project().voice_racks().next().unwrap().id;
        app.apply(StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.apply(crate::StudioCommand::browse_presets(&app))
            .unwrap();
        let revision = app.revision();
        let first = app.overlay_stamp().unwrap();
        let other = usize::from(app.preset_browser_view().unwrap().cursor == 0);
        app.apply_pointer_op(first.respond(SheetOp::ClickRow(other)))
            .unwrap();
        let selected = app.overlay_stamp().unwrap();
        assert!(first.same_rows(&selected));
        app.apply_pointer_op(first.respond(SheetOp::BrowserAction(crate::BrowserAction::Load)))
            .unwrap();
        assert_eq!(app.preset_browser_view().unwrap().cursor, other);
        app.editor
            .overlays
            .preset_browser_mut()
            .unwrap()
            .list
            .entries
            .swap(0, 1);
        app.apply_pointer_op(selected.respond(SheetOp::ActivateRow(other)))
            .unwrap();
        assert!(app.preset_browser_view().is_some());
        assert_eq!(app.revision(), revision);
        app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
            .unwrap();

        app.apply(Action::AddEffect {
            rack: RackRef::Rack(rack),
            kind: cadence_core::mixer::EffectKindTag::Filter,
        })
        .unwrap();
        let device = app.rack(rack).unwrap().chain.last().unwrap().id;
        app.apply(crate::StudioCommand::BrowseFilterGrooves(Some(device)))
            .unwrap();
        let revision = app.revision();
        let selected = app.overlay_stamp().unwrap();
        app.editor
            .overlays
            .groove_browser_mut()
            .unwrap()
            .list
            .entries
            .swap(0, 1);
        app.apply_pointer_op(selected.respond(SheetOp::ActivateRow(0)))
            .unwrap();
        assert!(app.groove_browser_view().is_some());
        assert_eq!(app.revision(), revision);
    }
}
