//! Saving where the musician chose. Whether another file is in the way is decided here alone, and
//! none is replaced until the musician or a script says so.
use crate::confirm::{ConfirmAction, Confirmation};
use crate::*;
use cadence_core::sampler::SampleData;
use cadence_core::stems::StemFiles;
use cadence_core::store::{numbered, BundleFolder};
use cadence_core::wav::WavFormat;

/// The longest name a saved sound can have, in characters.
pub(crate) const MAX_PRESET_NAME: usize = 80;

/// Something to save, and where.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Save {
    Project {
        path: PathBuf,
        then: AfterSave,
    },
    Bundle(PathBuf),
    Preset {
        /// The sound as it was when the musician chose to save it.
        preset: Box<RackPreset>,
        path: PathBuf,
        then: AfterSave,
    },
    MidiProfile(PathBuf),
    Take(PathBuf),
    Export {
        path: PathBuf,
        source: ExportSource,
        format: WavFormat,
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

/// A destination that may be written, which every save through [`HostIo`] takes. Anyone can name a
/// file that isn't there yet. Only this module makes one that replaces a file, so a new kind of
/// save becomes a `Save` and goes through `App::save`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approved(Destination);

impl Approved {
    /// A name nothing has. If a file turns up there first, the write fails and leaves it alone.
    pub fn unused(path: impl Into<PathBuf>) -> Self {
        Self(Destination::unused(path))
    }

    /// The song inside a bundle whose folder this is.
    pub fn bundled_song(&self) -> Self {
        let song = BundleFolder::at(self.path()).project;
        Self(self.0.with_path(song))
    }

    /// The recording a sampler is playing, for changes to its loop and cue points.
    pub(crate) fn sample_in_use(sample: &SampleData) -> Self {
        Self(Destination::replacing(&sample.resolved_path))
    }
}

impl std::ops::Deref for Approved {
    type Target = Destination;

    fn deref(&self) -> &Destination {
        &self.0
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
    /// The save holds all that it writes.
    Held,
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

    fn shape(&self) -> Shape {
        match self {
            Self::Bundle(_) => Shape::Bundle,
            Self::Export { source, .. } => match source {
                ExportSource::Arrangement {
                    mode: ExportMode::MasterAndStems,
                    ..
                } => Shape::Stems,
                ExportSource::Arrangement {
                    mode: ExportMode::MasterWav,
                    ..
                }
                | ExportSource::ActiveTake => Shape::File,
            },
            Self::Project { .. } | Self::Preset { .. } | Self::MidiProfile(_) | Self::Take(_) => {
                Shape::File
            }
        }
    }

    fn fills_a_folder(&self) -> bool {
        match self.shape() {
            Shape::File => false,
            Shape::Bundle | Shape::Stems => true,
        }
    }
}

/// What a save leaves on the disk.
enum Shape {
    File,
    /// A folder with a song and its samples.
    Bundle,
    /// A folder with a recording of each part.
    Stems,
}

fn shown(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

impl PendingSave {
    pub(crate) fn question(&self) -> Confirmation {
        let folder = |path: &Path| path.parent().map(shown).filter(|name| !name.is_empty());
        let place = shown(self.save.path());
        let (found, rest) = match self.save.shape() {
            Shape::Bundle => (format!("{place} already has a song in it."), ""),
            Shape::Stems => (
                format!("{place} already has stems in it."),
                " Stems with other names stay.",
            ),
            Shape::File => {
                let file = shown(&self.in_the_way);
                let found = match folder(&self.in_the_way) {
                    Some(folder) => format!("{file} is already in {folder}."),
                    None => format!("{file} is already there."),
                };
                (found, "")
            }
        };
        let file = shown(self.beside.path());
        let beside = match (&self.save, &self.beside) {
            (Save::Preset { preset, .. }, Save::Preset { preset: other, .. })
                if preset.name != other.name =>
            {
                format!("\u{201c}{}\u{201d} in {file}", other.name)
            }
            _ => file,
        };
        Confirmation::keep_both_or_replace(format!(
            "{found}\nKeep both saves this one as {beside}. Replacing can't be undone.{rest}"
        ))
    }
}

impl App {
    /// Save, or first find out what should happen to another file that has the name.
    pub(crate) fn save(&mut self, save: Save, consent: Consent) -> Result<Outcome> {
        self.check_can_save(&save)?;
        let save = self.with_own_spelling(self.with_named_folder(save));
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

    /// Write a copy of the song where a command line says, over whatever is there.
    pub fn save_output(&self, path: &Path) -> Result<()> {
        self.save_project(&Approved(Destination::replacing(path)))
    }

    /// The song's own grooves, which saving another groove adds to.
    pub(crate) fn groove_bank(&self) -> Approved {
        let presets = self.doc().asset_base().join("presets");
        Approved(Destination::replacing(presets.join("filter_grooves.json")))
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
        let take = || Subject::Take(self.session().takes().performance());
        let song = || Subject::Song(self.doc().identity());
        match save {
            Save::Project { .. } | Save::Bundle(_) => song(),
            Save::Preset { .. } => Subject::Held,
            Save::MidiProfile(_) => Subject::MidiProfile(self.active_midi_profile().id),
            Save::Take(_) => take(),
            Save::Export { source, .. } => match source {
                ExportSource::ActiveTake => take(),
                ExportSource::Arrangement { .. } => song(),
            },
        }
    }

    /// Say what is wrong before asking anything or rendering a sound.
    fn check_can_save(&self, save: &Save) -> Result<()> {
        let path = save.path();
        let (taken, kind, needed) = match save.fills_a_folder() {
            true => (self.io().is_file(path), "a file", "folder"),
            false => (self.io().is_dir(path), "a folder", "file"),
        };
        let blank = match path.file_name() {
            Some(name) => name.to_string_lossy().trim().is_empty(),
            None => path.as_os_str().is_empty(),
        };
        ensure!(!blank, "Type a name for the {needed} first.");
        ensure!(!taken, "{} is {kind}. Choose another name.", path.display());
        match save {
            Save::MidiProfile(path) => self.check_midi_profile_readable(path),
            Save::Take(_) => self.session().takes().require_material(),
            Save::Project { .. } | Save::Bundle(_) | Save::Preset { .. } | Save::Export { .. } => {
                Ok(())
            }
        }
    }

    /// `.` and `..` stand for folders with names, which a numbered folder goes beside.
    fn with_named_folder(&self, save: Save) -> Save {
        let path = save.path();
        let unnamed = save.fills_a_folder() && path.file_name().is_none();
        match self.io().canonicalize(path) {
            Ok(folder) if unnamed => save.at(folder),
            _ => save,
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
        let files = match save.shape() {
            Shape::File => vec![path.to_owned()],
            Shape::Bundle => vec![BundleFolder::at(path).project],
            Shape::Stems => {
                let stems = StemFiles::new(self.doc().project(), self.doc().flags(), path);
                stems.paths().map(Path::to_owned).collect()
            }
        };
        let own = match save {
            Save::Project { .. } => {
                let named = !self.doc().is_untitled();
                named.then(|| self.doc().save_path().clone())
            }
            Save::MidiProfile(_) => self.active_midi_profile_file(),
            // A bundle is a copy. Making one over the song in hand would save changes to it that
            // the musician can still throw away.
            Save::Bundle(_) | Save::Preset { .. } | Save::Take(_) | Save::Export { .. } => None,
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
            .map(|path| self.renamed(save.at(path)))
            .with_context(|| format!("No free name beside {}", save.path().display()))
    }

    /// Sounds are listed by name, so one kept beside another with its name needs its own.
    fn renamed(&self, mut save: Save) -> Save {
        if let Save::Preset { preset, .. } = &mut save {
            let listed = self.presets().entries().iter();
            let taken = listed.map(|item| item.name.as_str());
            preset.name = unique_name(&preset.name, taken, Some(MAX_PRESET_NAME));
        }
        save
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
            Save::Preset { preset, then, .. } => {
                self.write_rack_preset(&preset, &to)?;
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
                format,
                sample_rate,
                ..
            } => {
                self.set_status(format!("Rendering → {}…", to.path().display()));
                Ok(Outcome {
                    export: Some(ExportRequest {
                        destination: to,
                        format,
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
    use cadence_core::midi_map::MidiProfile;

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
            app.press_keys(["End"]).unwrap();
            // Rendering takes a while, and a file that turns up meanwhile stays.
            let free = render(&mut app, "Enter").export.unwrap().destination;
            assert_eq!((free.path(), free.replaces()), (to.as_path(), false));

            io.insert_file(&taken, THEIRS.to_vec());
            assert!(render(&mut app, "Enter").export.is_none());
            let beside = render(&mut app, "Enter").export.unwrap().destination;
            assert!(!io.exists(beside.path()));
            assert!(!beside.replaces());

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
        let path = PathBuf::from("/set/mine");
        let mix = Save::Export {
            path: path.clone(),
            source: ExportSource::ActiveTake,
            format: WavFormat::Pcm24,
            sample_rate: 48_000,
        };
        let load: fn(&mut App) = |app| {
            let path = "/set/other.take.jsonl".into();
            app.apply(Action::LoadTake { path }).unwrap();
        };
        let discard: fn(&mut App) = |app| {
            app.apply(Action::DiscardTake).unwrap();
        };
        for save in [Save::Take(path.clone()), mix] {
            for change in [record_take, load, discard] {
                let (io, mut app) = studio();
                let other = Save::Take("/set/other.take.jsonl".into());
                app.save(other, Consent::Withheld).unwrap();
                io.insert_file(&path, THEIRS.to_vec());
                app.save(save.clone(), Consent::Ask).unwrap();
                assert!(app.in_confirm_mode());
                change(&mut app);
                assert!(app.press_keys(["y"]).is_err());
                assert_eq!(io.read_file(&path).unwrap(), THEIRS);
            }
        }
    }

    #[test]
    fn an_answer_about_one_controller_never_saves_another() {
        let (io, mut app) = studio();
        let named = |id: &str| MidiProfile {
            id: id.into(),
            ..MidiProfile::default()
        };
        let file = "/set/keys.midi.json";
        io.insert_midi_profile(file, named("theirs"));
        io.insert_midi_profile("controllers/studio.midi.json", named("studio"));
        save_from_hub(&mut app, 4, file);
        assert!(app.in_confirm_mode());
        app.apply(Action::SetMidiProfile {
            profile: "studio".into(),
        })
        .unwrap();
        assert!(app.press_keys(["y"]).is_err());
        assert_eq!(io.saved_midi_profile(file).unwrap().id, "theirs");
    }

    #[test]
    fn a_take_that_ends_while_you_are_asked_is_still_the_one_you_save() {
        let (io, mut app) = studio();
        app.apply(Action::Play { playing: true }).unwrap();
        app.advance(16);
        let file = "/set/e.take.jsonl";
        io.insert_file(file, THEIRS.to_vec());
        save_from_hub(&mut app, 5, file);
        app.apply(Action::Stop).unwrap();
        app.press_keys(["y"]).unwrap();
        let (saved, played) = (io.saved_take(file).unwrap(), app.current_take().unwrap());
        assert_eq!(saved.end_step, played.end_step);
        assert_eq!(saved.header.start_step, played.header.start_step);
    }

    #[test]
    fn a_sound_is_saved_as_it_was_when_asked() {
        let (io, mut app) = studio();
        let rack = app.active_voice_rack_id().unwrap();
        let sound = app.voice_patch(rack).unwrap().clone();
        io.insert_file("/set/c.preset.json", THEIRS.to_vec());
        save_from_hub(&mut app, 3, "/set/c.preset.json");
        let other = RackPreset::new("Bell", None, RackPatch::default_kit());
        app.apply_loaded_rack_preset(rack, other).unwrap();
        app.press_keys(["y"]).unwrap();
        let saved = io.load_preset(Path::new("/set/c.preset.json")).unwrap();
        assert_eq!(saved.patch, sound);
    }

    #[test]
    fn a_sound_kept_beside_another_is_renamed_only_if_the_browser_has_its_name() {
        for (folder, name) in [("/studio/presets", "Bass 2"), ("/set", "Bass")] {
            let (io, mut app) = studio();
            let rack = app.active_voice_rack_id().unwrap();
            let rename = Action::RenameRack {
                rack,
                name: "Bass".into(),
            };
            app.apply(rename).unwrap();
            let first = format!("{folder}/c.preset.json");
            save_from_hub(&mut app, 3, &first);
            assert!(!app.in_confirm_mode());

            save_from_hub(&mut app, 3, &first);
            let Some(ActiveOverlay::Confirm(ConfirmAction::ReplaceFile(pending))) =
                app.overlays().top()
            else {
                panic!("no question about {first}");
            };
            let told = pending.question().message.contains("Bass 2");
            assert_eq!(told, name == "Bass 2");
            app.press_keys(["Enter"]).unwrap();
            let beside = format!("{folder}/c-2.preset.json");
            assert_eq!(io.load_preset(Path::new(&beside)).unwrap().name, name);
        }
    }

    #[test]
    fn a_bundle_over_the_song_in_hand_is_not_a_quiet_way_to_save_it() {
        let io = Arc::new(MemoryHostIo::new("/studio/set"));
        let song = PathBuf::from("/studio/set/project.json");
        let mut app = App::new_with_host_io(Project::demo(), song, io.clone()).unwrap();
        app.quick_save().unwrap();
        let saved = io.saved_document("/studio/set/project.json");
        app.apply(Action::SetTempo { bpm: 77.0 }).unwrap();
        // The folder it is in has a name, so the other one goes beside it.
        save_from_hub(&mut app, 2, ".");
        assert!(app.in_confirm_mode());
        assert_eq!(io.saved_document("/studio/set/project.json"), saved);
        app.press_keys(["Enter"]).unwrap();
        assert_eq!(io.saved_document("/studio/set/project.json"), saved);
        let beside = io.saved_document("/studio/set-2/project.json").unwrap().0;
        assert_eq!(beside.bpm.as_f64(), 77.0);
    }

    #[test]
    fn nothing_is_asked_about_a_save_that_cannot_happen() {
        let io = Arc::new(MemoryHostIo::new("/studio"));
        let song = PathBuf::from("/studio/song.json");
        let mut app = App::new_with_host_io(Project::demo(), song, io.clone()).unwrap();
        io.insert_file("/set/e.take.jsonl", THEIRS.to_vec());
        io.create_dir_all(Path::new("/set/a.json")).unwrap();
        let take = Save::Take("/set/e.take.jsonl".into());
        let song = Save::Project {
            path: "/set/a.json".into(),
            then: AfterSave::Stay,
        };
        let folder = Save::Bundle("/set/e.take.jsonl".into());
        let unnamed = Save::Bundle(PathBuf::new());
        let blank = Save::MidiProfile("/set/  ".into());
        for (save, problem) in [
            (unnamed, "Type a name for the folder"),
            (blank, "Type a name for the file"),
            (take, "No take has been recorded"),
            (song, "is a folder"),
            (folder, "is a file"),
        ] {
            let error = app.save(save, Consent::Ask).unwrap_err();
            assert!(error.to_string().contains(problem), "{error}");
            assert!(!app.in_confirm_mode());
        }
    }

    #[test]
    fn an_export_of_some_bars_lasts_as_long_as_they_do() {
        let (_, mut app) = studio();
        let export = Action::Export {
            to: Destination::unused("/set/mix.wav"),
            bars: Some(2),
            format: WavFormat::Float32,
        };
        let request = app.apply(export).unwrap().export.unwrap();
        let end = app.project().bar_map().bar_start(2);
        let two_bars = ExportSource::Arrangement {
            mode: ExportMode::MasterWav,
            start_step: 0,
            steps: end,
        };
        assert_eq!(request.source, two_bars);
        assert_eq!(request.format, WavFormat::Float32);
    }

    #[test]
    fn a_new_song_goes_home_when_the_editor_was_opened_from_the_dock() {
        let io = Arc::new(MemoryHostIo::new("/"));
        io.set_home_dir("/home/musician");
        io.set_bundled_examples_dir("/app/examples");
        let example = PathBuf::from("/app/examples/afterglow/project.json");
        let mut app = App::new_with_host_io(Project::demo(), example, io).unwrap();
        app.apply(Action::New { title: None }).unwrap();
        assert_eq!(app.doc().asset_base(), Path::new("/home/musician"));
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
