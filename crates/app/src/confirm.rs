//! Confirmation choices shared by keyboard, pointer, and the visible prompt.
pub(crate) mod project;
use crate::commands::ConfirmVerb;
use crate::*;
use project::ProjectRequest;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ConfirmAction {
    Quit,
    Project(ProjectRequest),
    LoadTake { path: PathBuf, generation: u64 },
    DeleteRack(Id),
    DeleteEffect(Id),
    DeleteNode(Id),
    DeleteLane(Id),
    DeleteSection(Id),
    DiscardTake { generation: u64 },
    ClearMidiMappings,
    SwitchMidiProfile(String),
}

#[derive(Clone, Copy)]
enum Choice {
    Confirm,
    SaveProject(&'static str),
    SaveAs,
    SaveTake,
}

#[derive(Clone, Copy)]
pub(crate) struct ConfirmButtons {
    pub(crate) confirm_label: &'static str,
    primary: Choice,
}

impl ConfirmButtons {
    pub(crate) fn save_label(self) -> Option<&'static str> {
        match self.primary {
            Choice::Confirm => None,
            Choice::SaveProject(label) => Some(label),
            Choice::SaveAs => Some("Save As…"),
            Choice::SaveTake => Some("Save Take & Load"),
        }
    }

    fn resolve(self, verb: ConfirmVerb) -> Option<Choice> {
        match verb {
            ConfirmVerb::Primary => Some(self.primary),
            ConfirmVerb::Confirm => Some(Choice::Confirm),
            ConfirmVerb::SaveAndContinue => self.save_label().map(|_| self.primary),
        }
    }
}

pub(crate) struct Confirmation {
    pub(crate) title: &'static str,
    pub(crate) message: String,
    pub(crate) buttons: ConfirmButtons,
}

impl App {
    pub fn confirm_prompt(&self) -> Option<(&'static str, String)> {
        let sheet = self.confirmation(self.overlays().confirm()?);
        Some((sheet.title, sheet.message))
    }

    /// Describe the question and its available responses together. Every
    /// input resolves the primary action shown for the current document.
    pub(crate) fn confirmation(&self, action: &ConfirmAction) -> Confirmation {
        let plain = |confirm_label, title, message| Confirmation {
            title,
            message,
            buttons: ConfirmButtons {
                confirm_label,
                primary: Choice::Confirm,
            },
        };
        let project = |clean, before: &str, discard, save| {
            if !self.dirty() {
                return clean;
            }
            let (message, primary) = if self.doc().is_untitled() {
                (
                    format!("This project has unsaved changes.\nChoose Save As… before {before}."),
                    Choice::SaveAs,
                )
            } else {
                (
                    format!(
                        "This project has unsaved changes.\nSave before {before}, or discard them?"
                    ),
                    Choice::SaveProject(save),
                )
            };
            Confirmation {
                title: "UNSAVED MATERIAL",
                message,
                buttons: ConfirmButtons {
                    confirm_label: discard,
                    primary,
                },
            }
        };
        match action {
            ConfirmAction::Quit => project(
                plain("Quit", "QUIT CADENCE", "Quit Cadence now?".into()),
                "quitting",
                "Discard & Quit",
                "Save & Quit",
            ),
            ConfirmAction::Project(ProjectRequest::New(_)) => project(
                plain(
                    "New Project",
                    "NEW PROJECT",
                    "Start a fresh blank project?".into(),
                ),
                "starting a new project",
                "Discard & New",
                "Save & New",
            ),
            ConfirmAction::Project(ProjectRequest::Open(_)) => project(
                plain("Open", "OPEN PROJECT", "Open the selected project?".into()),
                "opening another project",
                "Discard & Open",
                "Save & Open",
            ),
            ConfirmAction::Project(ProjectRequest::ImportExternal(path)) => {
                let label = find_import_format_for_path(self.io().as_ref(), path)
                    .map_or("external song", |spec| spec.label);
                project(
                    plain(
                        "Import",
                        "IMPORT SONG",
                        format!("Import {label} into a new project?"),
                    ),
                    &format!("importing {label}"),
                    "Discard & Import",
                    "Save & Import",
                )
            }
            ConfirmAction::LoadTake { .. } if self.session().takes().needs_confirmation() => {
                Confirmation {
                    title: "UNSAVED TAKE",
                    message:
                        "The current take has not been saved.\nSave before loading, or discard it?"
                            .into(),
                    buttons: ConfirmButtons {
                        confirm_label: "Discard Take & Load",
                        primary: Choice::SaveTake,
                    },
                }
            }
            ConfirmAction::LoadTake { .. } => {
                plain("Load Take", "LOAD TAKE", "Load the selected take?".into())
            }
            ConfirmAction::DeleteRack(id) => plain(
                "Delete",
                "DELETE RACK",
                self.rack_delete_summary(*id)
                    .unwrap_or_else(|_| "Rack missing".into()),
            ),
            ConfirmAction::DeleteEffect(id) => plain(
                "Delete",
                "DELETE EFFECT",
                self.effect_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete effect?".into()),
            ),
            ConfirmAction::DeleteNode(id) => plain(
                "Delete",
                "DELETE NODE",
                self.node_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete node?".into()),
            ),
            ConfirmAction::DeleteLane(id) => plain(
                "Delete",
                "DELETE LANE",
                self.lane_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete lane?".into()),
            ),
            ConfirmAction::DeleteSection(id) => plain(
                "Delete",
                "DELETE SECTION",
                self.song_form()
                    .delete_question(*id)
                    .unwrap_or_else(|_| "Delete section?".into()),
            ),
            ConfirmAction::DiscardTake { .. } => plain(
                "Discard Take",
                "DISCARD TAKE",
                "Discard this unsaved take and its marks?".into(),
            ),
            ConfirmAction::ClearMidiMappings => {
                let count = self.config().midi_mappings.len();
                plain(
                    "Clear All",
                    "CLEAR USER MIDI MAPPINGS",
                    format!(
                        "Clear {count} user MIDI mapping{}? Built-in profile bindings remain.",
                        if count == 1 { "" } else { "s" }
                    ),
                )
            }
            ConfirmAction::SwitchMidiProfile(target_id) => {
                let target_name = cadence_core::midi_map::MidiProfile::by_id(target_id).name;
                let detail = match (
                    self.midi().custom_profile(),
                    self.config().midi_mappings.len(),
                ) {
                    (Some(custom), 0) => format!(
                        "Switch profile to {target_name}? Unloads custom profile '{}'.",
                        custom.name
                    ),
                    (Some(custom), n) => format!(
                        "Switch profile to {target_name}? Unloads custom profile '{}' \
                         and clears {n} user mapping{}.",
                        custom.name,
                        if n == 1 { "" } else { "s" }
                    ),
                    (None, n) => format!(
                        "Switch profile to {target_name}? Clears {n} user mapping{}.",
                        if n == 1 { "" } else { "s" }
                    ),
                };
                plain("Switch", "SWITCH MIDI PROFILE", detail)
            }
        }
    }

    pub(crate) fn respond_to_confirm(&mut self, verb: ConfirmVerb) -> Result<Outcome> {
        let Some(choice) = self
            .overlays()
            .confirm()
            .and_then(|action| self.confirmation(action).buttons.resolve(verb))
        else {
            return Ok(Outcome::default());
        };
        let Some(action) = self.overlays_mut().take_confirm() else {
            return Ok(Outcome::default());
        };
        if let ConfirmAction::LoadTake { generation, .. }
        | ConfirmAction::DiscardTake { generation } = &action
        {
            ensure!(
                *generation == self.session().takes().generation,
                "Take changed. Choose the take action again."
            );
        }
        let mut out = match choice {
            Choice::Confirm => return self.execute_confirmed_action(action),
            Choice::SaveAs => {
                self.open_save_before(action);
                return Ok(Outcome::default());
            }
            Choice::SaveProject(_) => self.apply_save(self.doc().save_path().clone())?,
            Choice::SaveTake => {
                self.finish_active_take()?;
                self.save_take_action(None)?
            }
        };
        out.merge(self.execute_confirmed_action(action)?);
        Ok(out)
    }

    pub(crate) fn execute_confirmed_action(&mut self, action: ConfirmAction) -> Result<Outcome> {
        match action {
            ConfirmAction::Quit => {
                self.finish_take_for_exit()?;
                Ok(Outcome {
                    quit: true,
                    discard_recovery: self.dirty(),
                    ..Outcome::default()
                })
            }
            ConfirmAction::Project(request) => self.install_project(request),
            ConfirmAction::LoadTake { path, .. } => {
                let out = self.load_take_action(path)?;
                self.overlays_mut().take_file_hub();
                Ok(out)
            }
            ConfirmAction::DeleteRack(rack) => self.delete_rack_safe(rack),
            ConfirmAction::DeleteEffect(device) => self.apply_delete_effect(device),
            ConfirmAction::DeleteNode(node) => self.delete_node_safe(node),
            ConfirmAction::DeleteLane(lane) => self.delete_lane_safe(lane),
            ConfirmAction::DeleteSection(section) => self.delete_section_confirmed(section),
            ConfirmAction::DiscardTake { .. } => self.discard_take_action(),
            ConfirmAction::ClearMidiMappings => Ok(self.clear_user_midi_mappings()),
            ConfirmAction::SwitchMidiProfile(target_id) => {
                Ok(self.apply_builtin_midi_profile(&target_id, true))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pointer::SheetOp;
    use crate::view::{AudioSnapshot, OverlayView};

    #[test]
    fn quit_buttons_and_keys_save_or_discard_only_as_advertised() {
        for (key, button, saves) in [
            (Some("Enter"), None, true),
            (Some("s"), None, true),
            (Some("y"), None, false),
            (None, Some(2), true),
            (None, Some(0), false),
        ] {
            let io = Arc::new(MemoryHostIo::new("/virtual"));
            let mut app =
                App::new_with_host_io(Project::demo(), "song.json".into(), io.clone()).unwrap();
            app.apply(Action::SetTempo { bpm: 132.0 }).unwrap();
            app.press_keys(["Ctrl+q"]).unwrap();
            let frame = app.frame_view(&AudioSnapshot::default(), "silent");
            assert!(matches!(
                frame.overlay,
                Some(OverlayView::Confirm {
                    save_label: Some("Save & Quit"),
                    confirm_label: "Discard & Quit",
                    ..
                })
            ));
            assert!(app
                .hints()
                .contains(&("Enter / S".into(), "save & quit".into())));
            assert!(app.hints().contains(&("Y".into(), "discard & quit".into())));
            let out = if let Some(key) = key {
                app.press_keys([key]).unwrap().pop().unwrap()
            } else {
                app.apply_pointer_op(
                    app.overlay_stamp()
                        .unwrap()
                        .respond(SheetOp::ActivateButton(button.unwrap())),
                )
                .unwrap()
            };
            assert!(out.quit);
            assert_eq!(out.discard_recovery, !saves);
            assert_eq!(app.dirty(), !saves);
            assert_eq!(
                io.saved_document("song.json")
                    .map(|(project, _)| project.bpm.as_f64()),
                saves.then_some(132.0)
            );
        }
    }

    #[test]
    fn take_confirmation_cannot_replace_a_different_recording() {
        for load in [true, false] {
            let mut app = App::new_in_memory(Project::demo(), "song.json".into()).unwrap();
            app.apply(Action::SetTakeArmed { armed: true }).unwrap();
            app.apply(Action::Play { playing: true }).unwrap();
            app.apply(Action::SetTempo { bpm: 137.0 }).unwrap();
            app.advance(16);
            app.apply(Action::Stop).unwrap();
            if load {
                app.load_or_confirm_take("other.take.jsonl".into()).unwrap();
            } else {
                app.request_discard_take().unwrap();
            }
            assert!(app.in_confirm_mode());
            app.apply(Action::Play { playing: true }).unwrap();
            let err = app.press_keys(["Enter"]).unwrap_err();
            assert!(err.to_string().contains("Take changed"));
            assert!(app.take_recording().is_some());
            assert!(!app.in_confirm_mode());
            app.apply(Action::Stop).unwrap();
            assert_eq!(app.current_take().unwrap().events.len(), 1);
        }
    }

    #[test]
    fn save_as_continues_only_from_the_original_save_tab() {
        for (keys, same_sheet) in [
            (vec!["Enter"], true),
            (vec!["Left", "Right", "Enter"], false),
            (vec!["Esc", "Ctrl+Shift+s", "Enter"], false),
        ] {
            let mut app = App::new_in_memory(Project::demo(), "song.json".into()).unwrap();
            app.apply(Action::New { title: None }).unwrap();
            app.apply(Action::SetTempo { bpm: 132.0 }).unwrap();
            app.press_keys(["Ctrl+q", "Enter"]).unwrap();
            let host = app
                .apply(Action::Save {
                    path: "host.json".into(),
                })
                .unwrap();
            assert!(!host.quit && !host.discard_recovery);
            assert_eq!(app.mode_name(), "FILES");
            let out = app.press_keys(keys).unwrap().pop().unwrap();
            assert_eq!(out.quit, same_sheet);
            assert!(!out.discard_recovery);
        }
    }
}
