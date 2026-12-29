//! Saving where the musician chose. Whether another file is in the way is decided here alone, and
//! none is replaced until the musician or a script says so.
use crate::confirm::{ConfirmAction, Confirmation};
use crate::*;
use cadence_core::stems::StemFiles;
use cadence_core::store::{numbered, BundleFolder};

/// Something to save, and where.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Save {
    Project {
        path: PathBuf,
        then: AfterSave,
    },
    Bundle(PathBuf),
    Preset {
        rack: Id,
        name: String,
        category: Option<String>,
        path: PathBuf,
        then: AfterSave,
    },
    MidiProfile(PathBuf),
    Take(PathBuf),
    Export {
        path: PathBuf,
        source: ExportSource,
        sample_rate: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AfterSave {
    /// Leave any open sheet as it is.
    Stay,
    /// Close File Hub, then do what was waiting for the song to be saved.
    CloseHub(Option<Box<ConfirmAction>>),
    /// Close the Save Preset form.
    CloseForm,
}

/// Whether another file may be replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Consent {
    /// Ask the musician.
    Ask,
    /// The system's own dialog has asked, or the script says so.
    Given,
    /// There is nobody to ask, so refuse.
    Withheld,
}

/// A destination that has been through [`App::save`]. Writing a musician's file takes one, and only
/// this module makes them.
pub(crate) struct Approved(Destination);

impl Approved {
    pub(crate) fn to(&self) -> &Destination {
        &self.0
    }

    pub(crate) fn path(&self) -> &Path {
        self.0.path()
    }
}

/// What has the name that a save wants.
enum Occupant {
    Nobody,
    /// The file being saved again.
    Own,
    Other(PathBuf),
}

/// A save that waits for an answer about the file in its way.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PendingSave {
    save: Save,
    in_the_way: PathBuf,
    /// The same save under the next free name.
    beside: Save,
    subject: Subject,
}

/// What a waiting save would write. An answer given after it changed must not save something else.
#[derive(Clone, Debug, PartialEq)]
enum Subject {
    Song(u64),
    Take(u64),
    MidiProfile(String),
}

impl Consent {
    /// What a scripted save says about replacing.
    pub(crate) fn from_script(to: &Destination) -> Self {
        match to.replaces() {
            true => Self::Given,
            false => Self::Withheld,
        }
    }
}

impl Save {
    fn path(&self) -> &Path {
        match self {
            Self::Bundle(path) | Self::MidiProfile(path) | Self::Take(path) => path,
            Self::Project { path, .. } | Self::Preset { path, .. } | Self::Export { path, .. } => {
                path
            }
        }
    }

    fn at(&self, new: PathBuf) -> Self {
        let mut moved = self.clone();
        match &mut moved {
            Self::Bundle(path) | Self::MidiProfile(path) | Self::Take(path) => *path = new,
            Self::Project { path, .. } | Self::Preset { path, .. } | Self::Export { path, .. } => {
                *path = new;
            }
        }
        moved
    }

    fn is_stems(&self) -> bool {
        let Self::Export { source, .. } = self else {
            return false;
        };
        let mode = match source {
            ExportSource::Arrangement { mode, .. } => *mode,
            ExportSource::ActiveTake => ExportMode::MasterWav,
        };
        mode == ExportMode::MasterAndStems
    }

    fn fills_a_folder(&self) -> bool {
        matches!(self, Self::Bundle(_)) || self.is_stems()
    }

    fn saves_the_take(&self) -> bool {
        let of_take = |source: &ExportSource| *source == ExportSource::ActiveTake;
        matches!(self, Self::Take(_))
            || matches!(self, Self::Export { source, .. } if of_take(source))
    }
}

fn shown(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

impl PendingSave {
    pub(crate) fn question(&self) -> Confirmation {
        let folder = |path: &Path| path.parent().map(shown).filter(|name| !name.is_empty());
        let found = match &self.save {
            Save::Bundle(path) => format!("{} already has a song in it.", shown(path)),
            save if save.is_stems() => format!("{} already has stems in it.", shown(save.path())),
            _ => match folder(&self.in_the_way) {
                Some(folder) => format!("{} is already in {folder}.", shown(&self.in_the_way)),
                None => format!("{} is already there.", shown(&self.in_the_way)),
            },
        };
        let beside = shown(self.beside.path());
        Confirmation::keep_both_or_replace(format!(
            "{found}\nKeep both saves this one as {beside}. Replacing can't be undone."
        ))
    }
}

impl App {
    /// Save, or first find out what should happen to another file that has the name.
    pub(crate) fn save(&mut self, save: Save, consent: Consent) -> Result<Outcome> {
        if let Save::MidiProfile(path) = &save {
            self.check_midi_profile_readable(path)?;
        }
        let save = self.with_own_spelling(save);
        let replaces = match self.occupant(&save) {
            Occupant::Nobody => false,
            Occupant::Own => true,
            Occupant::Other(_) if consent == Consent::Given => true,
            Occupant::Other(file) if consent == Consent::Withheld => anyhow::bail!(
                "{} already exists. Choose another name, or set `replace` to write over it.",
                file.display()
            ),
            Occupant::Other(in_the_way) => {
                let beside = self.beside(&save)?;
                let subject = self.subject(&save);
                self.set_status(format!("{} is already there", shown(&in_the_way)));
                self.open_confirm_overlay(ConfirmAction::ReplaceFile(PendingSave {
                    save,
                    in_the_way,
                    beside,
                    subject,
                }));
                return Ok(Outcome::default());
            }
        };
        self.write(save, replaces)
    }

    /// Save the song to its own file.
    pub(crate) fn quick_save(&mut self) -> Result<Outcome> {
        let path = self.doc().save_path().clone();
        let then = AfterSave::Stay;
        self.save(Save::Project { path, then }, Consent::Ask)
    }

    pub(crate) fn replace_file(&mut self, pending: PendingSave) -> Result<Outcome> {
        self.check_pending(&pending)?;
        self.write(pending.save, true)
    }

    pub(crate) fn keep_both_files(&mut self, pending: PendingSave) -> Result<Outcome> {
        self.check_pending(&pending)?;
        self.write(pending.beside, false)
    }

    fn check_pending(&self, pending: &PendingSave) -> Result<()> {
        ensure!(
            self.subject(&pending.save) == pending.subject,
            "What you were saving has changed. Save it again."
        );
        Ok(())
    }

    fn subject(&self, save: &Save) -> Subject {
        match save {
            Save::MidiProfile(_) => Subject::MidiProfile(self.active_midi_profile().id),
            _ if save.saves_the_take() => Subject::Take(self.session().takes().generation),
            _ => Subject::Song(self.doc().identity()),
        }
    }

    /// A controller profile typed in another letter case is still the file in use.
    fn with_own_spelling(&mut self, save: Save) -> Save {
        let Save::MidiProfile(path) = &save else {
            return save;
        };
        // Changes made to the file by hand since the last look belong in what is saved.
        self.rescan_controllers();
        let own = self.active_midi_profile_file();
        match own.filter(|own| self.same_file(own, path)) {
            Some(own) => Save::MidiProfile(own),
            None => save,
        }
    }

    fn same_file(&self, a: &Path, b: &Path) -> bool {
        let place = |path: &Path| self.io().canonicalize(path).ok();
        self.io().exists(a) && self.io().exists(b) && place(a) == place(b)
    }

    fn occupant(&self, save: &Save) -> Occupant {
        let path = save.path();
        let files = match save {
            Save::Bundle(_) => vec![BundleFolder::at(path).project],
            _ if save.is_stems() => {
                let stems = StemFiles::new(self.doc().project(), self.doc().flags(), path);
                stems.paths().map(Path::to_owned).collect()
            }
            _ => vec![path.to_owned()],
        };
        let own = match save {
            Save::Project { .. } | Save::Bundle(_) if !self.doc().is_untitled() => {
                Some(self.doc().save_path().clone())
            }
            Save::MidiProfile(_) => self.active_midi_profile_file(),
            _ => None,
        };
        match files.into_iter().find(|file| self.io().is_file(file)) {
            None => Occupant::Nobody,
            Some(file) if own.is_some_and(|own| self.same_file(&own, &file)) => Occupant::Own,
            Some(file) => Occupant::Other(file),
        }
    }

    fn beside(&self, save: &Save) -> Result<Save> {
        let path = save.path();
        let folder = path.file_name().filter(|_| save.fills_a_folder());
        (2..10_000)
            .map(|number| match folder {
                Some(name) => path.with_file_name(format!("{}-{number}", name.to_string_lossy())),
                None => numbered(path, number),
            })
            .find(|path| !self.io().exists(path))
            .map(|path| save.at(path))
            .with_context(|| format!("No free name beside {}", save.path().display()))
    }

    fn write(&mut self, save: Save, replaces: bool) -> Result<Outcome> {
        let to = match replaces {
            true => Destination::replacing(save.path()),
            false => Destination::unused(save.path()),
        };
        let to = Approved(to);
        match save {
            Save::Project { then, .. } => {
                let mut out = self.write_project(&to)?;
                out.merge(self.after_save(then)?);
                Ok(out)
            }
            Save::Bundle(_) => {
                self.write_portable_bundle(&to)?;
                Ok(Outcome::default())
            }
            Save::Preset {
                rack,
                name,
                category,
                then,
                ..
            } => {
                self.write_rack_preset(rack, &name, category, &to)?;
                self.after_save(then)
            }
            Save::MidiProfile(_) => {
                self.write_midi_profile(&to)?;
                Ok(Outcome::default())
            }
            Save::Take(_) => {
                let take = self.write_take(&to)?;
                self.set_status(format!(
                    "Saved take: {} → {}",
                    crate::view::take_description(self.take_bar_count(), take.events.len()),
                    to.path().display()
                ));
                Ok(Outcome::default())
            }
            Save::Export {
                source,
                sample_rate,
                ..
            } => {
                self.set_status(format!("Rendering → {}…", to.path().display()));
                Ok(Outcome {
                    export: Some(ExportRequest {
                        destination: to.0,
                        sample_rate,
                        source,
                    }),
                    ..Outcome::default()
                })
            }
        }
    }

    fn after_save(&mut self, then: AfterSave) -> Result<Outcome> {
        match then {
            AfterSave::Stay => Ok(Outcome::default()),
            AfterSave::CloseHub(waiting) => {
                self.overlays_mut().take_file_hub();
                waiting.map_or_else(
                    || Ok(Outcome::default()),
                    |action| self.execute_confirmed_action(*action),
                )
            }
            AfterSave::CloseForm => self.close_preset_form(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_hub::{FileDialogRequest, FileHubTab};

    const THEIRS: &[u8] = b"somebody else's work";

    /// A saved song with a take in hand.
    fn studio() -> (Arc<MemoryHostIo>, App) {
        let io = Arc::new(MemoryHostIo::new("/studio"));
        let song = PathBuf::from("/studio/song.json");
        let mut app = App::new_with_host_io(Project::demo(), song, io.clone()).unwrap();
        app.quick_save().unwrap();
        record_take(&mut app);
        (io, app)
    }

    fn record_take(app: &mut App) {
        app.apply(Action::SetTakeArmed { armed: true }).unwrap();
        app.apply(Action::Play { playing: true }).unwrap();
        app.advance(32);
        app.apply(Action::Stop).unwrap();
    }

    /// Type `path` into a row of File Hub's Save tab, then press Enter on it.
    fn save_from_hub(app: &mut App, row: usize, path: &str) {
        app.open_file_hub(FileHubTab::Save);
        app.press_keys(vec!["Down"; row]).unwrap();
        app.press_keys(["e", "Ctrl+u"]).unwrap();
        for c in path.chars() {
            app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
                .unwrap();
        }
        app.press_keys(["Enter", "Enter"]).unwrap();
    }

    #[test]
    fn a_song_sound_or_take_waits_for_an_answer_when_its_name_is_taken() {
        for (row, typed, file, beside) in [
            (1, "/set/a.json", "/set/a.json", "/set/a-2.json"),
            (2, "/set/b", "/set/b/project.json", "/set/b-2/project.json"),
            (
                3,
                "/set/c.preset.json",
                "/set/c.preset.json",
                "/set/c-2.preset.json",
            ),
            (
                5,
                "/set/e.take.jsonl",
                "/set/e.take.jsonl",
                "/set/e-2.take.jsonl",
            ),
        ] {
            for (answer, replaced, kept) in [
                ("Esc", false, false),
                ("Enter", false, true),
                ("y", true, false),
            ] {
                let (io, mut app) = studio();
                io.insert_file(file, THEIRS.to_vec());
                save_from_hub(&mut app, row, typed);
                assert!(app.in_confirm_mode(), "{typed}");
                assert_eq!(io.read_file(file).unwrap(), THEIRS);

                app.press_keys([answer]).unwrap();
                let there = io.read_bounded(Path::new(file), MAX_PROJECT_BYTES);
                let untouched = there.is_ok_and(|bytes| bytes == THEIRS);
                assert_eq!(!untouched, replaced, "{typed} after {answer}");
                assert_eq!(io.exists(Path::new(beside)), kept, "{typed} after {answer}");
                if answer == "Esc" {
                    // The typed path is still there to change.
                    let hub = app.overlays().file_hub().unwrap();
                    assert_eq!(hub.cursor, row);
                }
            }
        }
    }

    #[test]
    fn an_export_is_rendered_only_once_its_name_is_settled() {
        let render = |app: &mut App, key: &str| app.press_keys([key]).unwrap().pop().unwrap();
        for stems in [false, true] {
            let (io, mut app) = studio();
            app.open_file_hub(FileHubTab::Export);
            if stems {
                app.press_keys(["e", "Right", "Esc"]).unwrap();
            }
            let to = PathBuf::from(app.overlays().file_hub().unwrap().export_dest());
            let taken = match stems {
                true => to.join("00-Master.wav"),
                false => to.clone(),
            };
            io.insert_file(&taken, THEIRS.to_vec());
            app.press_keys(["End"]).unwrap();
            assert!(render(&mut app, "Enter").export.is_none());
            let beside = render(&mut app, "Enter").export.unwrap().destination;
            assert!(!io.exists(beside.path()) && !beside.replaces());

            assert!(render(&mut app, "Enter").export.is_none());
            let over = render(&mut app, "y").export.unwrap().destination;
            assert_eq!((over.path(), over.replaces()), (to.as_path(), true));
        }
    }

    #[test]
    fn saving_again_over_the_song_in_hand_asks_nothing() {
        let (io, mut app) = studio();
        app.apply(Action::SetTempo { bpm: 97.0 }).unwrap();
        save_from_hub(&mut app, 1, "/studio/song.json");
        assert!(!app.in_confirm_mode());
        let saved = io.saved_document("/studio/song.json").unwrap().0;
        assert_eq!(saved.bpm.as_f64(), 97.0);
    }

    #[test]
    fn the_systems_dialog_has_already_asked_about_a_file_but_not_about_a_folder() {
        let (io, mut app) = studio();
        let file = PathBuf::from("/set/e.take.jsonl");
        io.insert_file(&file, THEIRS.to_vec());
        let suggested = file.clone();
        app.apply_file_dialog_result(FileDialogRequest::SaveTake { suggested }, file.clone())
            .unwrap();
        assert!(!app.in_confirm_mode());
        assert!(io.saved_take(&file).is_some());

        let folder = PathBuf::from("/set/b");
        let song = folder.join("project.json");
        io.insert_file(&song, THEIRS.to_vec());
        let suggested = folder.clone();
        app.apply_file_dialog_result(FileDialogRequest::SaveBundleDir { suggested }, folder)
            .unwrap();
        assert!(app.in_confirm_mode());
        assert_eq!(io.read_file(&song).unwrap(), THEIRS);
    }

    #[test]
    fn a_script_replaces_a_file_only_when_it_says_so() {
        let (io, mut app) = studio();
        let file = Path::new("/set/a.json");
        io.insert_file(file, THEIRS.to_vec());
        let save = |to| Action::Save { to };
        let refused = app.apply(save(Destination::unused(file))).unwrap_err();
        assert!(refused.to_string().contains("/set/a.json"), "{refused}");
        assert!(!app.in_confirm_mode());
        assert_eq!(io.read_file(file).unwrap(), THEIRS);

        app.apply(save(Destination::replacing(file))).unwrap();
        assert!(io.saved_document(file).is_some());
        // It is the song in hand now.
        app.apply(save(Destination::unused(file))).unwrap();
    }

    #[test]
    fn an_answer_about_one_take_never_saves_the_next() {
        let (io, mut app) = studio();
        let file = "/set/e.take.jsonl";
        io.insert_file(file, THEIRS.to_vec());
        save_from_hub(&mut app, 5, file);
        assert!(app.in_confirm_mode());
        record_take(&mut app);
        assert!(app.press_keys(["y"]).is_err());
        assert_eq!(io.read_file(file).unwrap(), THEIRS);
    }

    #[test]
    fn a_new_song_is_never_offered_a_place_among_the_shipped_examples() {
        let io = Arc::new(MemoryHostIo::new("/studio"));
        io.set_bundled_examples_dir("/app/examples");
        let example = PathBuf::from("/app/examples/afterglow/project.json");
        let mut app = App::new_with_host_io(Project::demo(), example, io).unwrap();
        app.apply(Action::New { title: None }).unwrap();
        assert_eq!(app.doc().asset_base(), Path::new("/studio"));
        assert!(app.doc().save_path().starts_with("/studio"));
    }
}
