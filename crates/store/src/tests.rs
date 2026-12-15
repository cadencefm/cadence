use super::*;
use cadence_model::store::{Place, Step, Why};
use cadence_testkit::{bar_of, level, sampled};
use std::fs;
use std::io::ErrorKind;
use tempfile::TempDir;

fn names(directory: &TempDir) -> Vec<String> {
    let entries = fs::read_dir(directory.path()).unwrap();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_project_saved_is_the_project_loaded() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    let project = Project::sketch();
    assert_eq!(Disk::default().save(&path, &project), Ok(()));
    assert_eq!(Disk::default().load(&path), Ok(project));
    // Nothing is left beside it of how it was written.
    assert_eq!(names(&directory), ["song.json"]);
}

#[test]
fn saving_puts_the_whole_project_in_the_place_of_what_was_there() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    fs::write(&path, vec![b'x'; 200_000]).unwrap();
    let project = Project::sketch();
    assert_eq!(Disk::default().save(&path, &project), Ok(()));
    assert_eq!(fs::read(&path).unwrap(), project::encode(&project));
}

#[cfg(unix)]
#[test]
fn whoever_is_reading_what_was_there_never_reads_part_of_what_replaces_it() {
    use std::io::Read;
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    let was = vec![b'x'; 200_000];
    fs::write(&path, &was).unwrap();
    let mut reader = fs::File::open(&path).unwrap();
    assert_eq!(Disk::default().save(&path, &Project::sketch()), Ok(()));
    let mut read = Vec::new();
    reader.read_to_end(&mut read).unwrap();
    assert!(read == was, "what was there was written into");
}

#[test]
fn a_save_that_fails_leaves_what_was_there_and_nothing_beside_it() {
    let directory = TempDir::new().unwrap();
    // A directory is in the way of the name.
    let path = directory.path().join("song.json");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("kept"), b"kept").unwrap();
    assert!(matches!(
        Disk::default().save(&path, &Project::sketch()),
        Err(StoreError::Io(_))
    ));
    assert_eq!(names(&directory), ["song.json"]);
    assert_eq!(fs::read(path.join("kept")).unwrap(), b"kept");

    // And there is nowhere to write beside a name in a directory that is not there.
    let nowhere = directory.path().join("gone").join("song.json");
    assert_eq!(
        Disk::default().save(&nowhere, &Project::sketch()),
        Err(StoreError::Io(ErrorKind::NotFound))
    );
}

#[test]
fn a_file_this_user_may_not_write_is_not_written() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    fs::write(&path, b"kept").unwrap();
    let mut read_only = fs::metadata(&path).unwrap().permissions();
    read_only.set_readonly(true);
    fs::set_permissions(&path, read_only).unwrap();
    assert_eq!(
        Disk::default().save(&path, &Project::sketch()),
        Err(StoreError::ReadOnly)
    );
    assert_eq!(fs::read(&path).unwrap(), b"kept");
    assert_eq!(names(&directory), ["song.json"]);
}

#[cfg(unix)]
#[test]
fn a_file_its_owner_may_not_write_is_not_written_whoever_else_may() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    fs::write(&path, b"kept").unwrap();
    // The system lets whoever runs as root write anything, so there is nothing to ask.
    if fs::metadata(&path).unwrap().uid() == 0 {
        return;
    }
    // Its owner may only read it; everyone else may write it.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o466)).unwrap();
    assert_eq!(
        Disk::default().save(&path, &Project::sketch()),
        Err(StoreError::ReadOnly)
    );
    assert_eq!(fs::read(&path).unwrap(), b"kept");
    assert_eq!(names(&directory), ["song.json"]);
}

#[test]
fn what_a_read_would_refuse_is_not_written() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("kept");
    fs::write(&path, b"kept").unwrap();
    let refused = file::replace::<()>(&path, b"eleven long", 10);
    assert_eq!(refused, Err(StoreError::TooLarge));
    assert_eq!(fs::read(&path).unwrap(), b"kept");
    assert_eq!(names(&directory), ["kept"]);
    assert_eq!(file::replace::<()>(&path, b"ten bytes.", 10), Ok(()));
    assert_eq!(file::read::<()>(&path, 10), Ok(b"ten bytes.".to_vec()));
}

#[test]
fn a_project_written_longer_than_a_project_is_read_is_not_saved() {
    use cadence_model::material::kind::{Kind, ValueUnit};
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    // Curves written over the longest song, with no room between their values, fit in
    // a project's file; written as a project is written, they do not.
    let period = Kind::Values(ValueUnit::Normalized).longest();
    let curve = |id: u32| {
        let point = |step: u32| format!(r#"{{"step":{step},"value":0.5}}"#);
        let points: Vec<_> = (0..period).map(point).collect();
        let points = points.join(",");
        let values = format!(r#""unit":"normalized","period":{period},"mode":"hold""#);
        format!(r#"{{"id":{id},"body":{{"values":{{{values},"points":[{points}]}}}}}},"#)
    };
    let mut file = project::encode(&Project::sketch());
    let at = b"\"nodes\": [";
    let nodes = file
        .windows(at.len())
        .position(|bytes| bytes == at)
        .unwrap()
        + at.len();
    let curves: String = (1_000..1_004).map(curve).collect();
    file.splice(nodes..nodes, curves.bytes());
    fs::write(&path, &file).unwrap();
    assert!(file.len() as u64 <= project::MAX_BYTES, "{}", file.len());

    let project = Disk::default().load(&path).unwrap();
    assert!(project::encode(&project).len() as u64 > project::MAX_BYTES);
    assert_eq!(
        Disk::default().save(&path, &project),
        Err(StoreError::TooLarge)
    );
    assert!(
        fs::read(&path).unwrap() == file,
        "what was there was written over"
    );
    assert_eq!(names(&directory), ["song.json"]);
}

#[test]
fn a_save_opens_changes_and_removes_nothing_beside_its_target() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    let beside = [
        ".song.json.partial".to_owned(),
        file::own_name(0),
        file::own_name(1),
        format!(".cadence-{:x}-0.tmp", u32::MAX),
    ];
    for name in &beside {
        fs::write(directory.path().join(name), name).unwrap();
    }
    let project = Project::sketch();
    assert_eq!(Disk::default().save(&path, &project), Ok(()));
    assert_eq!(Disk::default().save(&path, &project), Ok(()));
    assert_eq!(Disk::default().load(&path), Ok(project));
    for name in &beside {
        let kept = fs::read(directory.path().join(name)).unwrap();
        assert_eq!(kept, name.as_bytes());
    }
    let mut kept: Vec<_> = beside.into_iter().chain(["song.json".into()]).collect();
    kept.sort();
    assert_eq!(names(&directory), kept);
}

#[test]
fn a_write_takes_a_name_of_its_own_that_nothing_has() {
    let directory = TempDir::new().unwrap();
    let folder = directory.path();
    for number in [0, 1, 3] {
        fs::write(folder.join(file::own_name(number)), b"kept").unwrap();
    }
    let (own, made) = file::create_own(folder, false, 0..).unwrap();
    assert_eq!(own, folder.join(file::own_name(2)));
    assert_eq!(made.metadata().unwrap().len(), 0);
    for number in [0, 1, 3] {
        let kept = fs::read(folder.join(file::own_name(number))).unwrap();
        assert_eq!(kept, b"kept");
    }
    // A write with no name left to take is refused, and what has them is left as it is.
    let taken = file::create_own(folder, false, [0, 1, 3]).map(drop);
    assert_eq!(
        taken.map_err(|error| error.kind()),
        Err(ErrorKind::AlreadyExists)
    );
    assert_eq!(fs::read(folder.join(file::own_name(0))).unwrap(), b"kept");
}

#[test]
fn a_name_as_long_as_a_name_may_be_is_saved() {
    let directory = TempDir::new().unwrap();
    let name = format!("{}.json", "s".repeat(250));
    let path = directory.path().join(&name);
    let project = Project::sketch();
    assert_eq!(Disk::default().save(&path, &project), Ok(()));
    assert_eq!(Disk::default().save(&path, &project), Ok(()));
    assert_eq!(Disk::default().load(&path), Ok(project));
    assert_eq!(names(&directory), [name]);
}

#[test]
fn saves_of_one_target_at_once_each_leave_it_whole() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    let projects = [Project::sketch(), bar_of(sampled(&["kits/kick.wav"]))];
    assert_eq!(Disk::default().save(&path, &projects[0]), Ok(()));
    std::thread::scope(|scope| {
        for writer in 0..8 {
            let (path, project) = (&path, &projects[writer % 2]);
            scope.spawn(move || {
                for _ in 0..40 {
                    assert_eq!(Disk::default().save(path, project), Ok(()));
                }
            });
        }
        let (path, projects) = (&path, &projects);
        scope.spawn(move || {
            for _ in 0..200 {
                let read = Disk::default().load(path).unwrap();
                assert!(projects.contains(&read));
            }
        });
    });
    assert!(projects.contains(&Disk::default().load(&path).unwrap()));
    assert_eq!(names(&directory), ["song.json"]);
}

#[test]
fn the_folder_of_a_name_with_none_is_the_current_one() {
    assert_eq!(file::folder_of(Path::new("song.json")), Path::new("."));
    assert_eq!(
        file::folder_of(Path::new("songs/song.json")),
        Path::new("songs")
    );
    assert_eq!(file::folder_of(Path::new("/song.json")), Path::new("/"));
}

#[cfg(unix)]
#[test]
fn a_new_file_in_the_place_of_a_file_is_private_until_it_has_that_files_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;

    let (own, private) = file::create_own(directory.path(), true, 0..).unwrap();
    assert_eq!(mode(&own), 0o600);
    drop(private);
    fs::remove_file(&own).unwrap();

    // Written, it has the permissions of the file it takes the place of.
    fs::write(&path, b"kept").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    assert_eq!(Disk::default().save(&path, &Project::sketch()), Ok(()));
    assert_eq!(mode(&path), 0o640);
}

#[cfg(unix)]
#[test]
fn saving_through_a_link_that_leads_nowhere_yet_writes_what_it_names() {
    use std::os::unix::fs::symlink;
    let directory = TempDir::new().unwrap();
    let link = directory.path().join("link.json");
    symlink("songs/kept.json", &link).unwrap();
    let songs = directory.path().join("songs");
    fs::create_dir(&songs).unwrap();

    let project = Project::sketch();
    assert_eq!(Disk::default().save(&link, &project), Ok(()));
    let is_link = fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink();
    assert!(is_link, "the link was replaced");
    assert_eq!(Disk::default().load(&songs.join("kept.json")), Ok(project));

    // Links that lead round in a circle lead nowhere to write.
    let (one, other) = (directory.path().join("one"), directory.path().join("other"));
    symlink(&other, &one).unwrap();
    symlink(&one, &other).unwrap();
    let circle = Disk::default().save(&one, &Project::sketch());
    assert!(matches!(circle, Err(StoreError::Io(_))), "{circle:?}");
    assert!(fs::symlink_metadata(&one).unwrap().file_type().is_symlink());
}

#[cfg(unix)]
#[test]
fn saving_through_a_link_replaces_what_it_points_to_and_keeps_who_may_read_it() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let directory = TempDir::new().unwrap();
    let kept = directory.path().join("kept.json");
    let link = directory.path().join("link.json");
    fs::write(&kept, b"{}").unwrap();
    fs::set_permissions(&kept, fs::Permissions::from_mode(0o600)).unwrap();
    symlink(&kept, &link).unwrap();

    let project = Project::sketch();
    assert_eq!(Disk::default().save(&link, &project), Ok(()));
    assert!(fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(Disk::default().load(&kept), Ok(project));
    assert_eq!(
        fs::metadata(&kept).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn what_is_not_a_file_is_refused_without_being_opened() {
    let directory = TempDir::new().unwrap();
    let folder = directory.path().join("song.json");
    fs::create_dir(&folder).unwrap();
    let disk = Disk::default();
    assert_eq!(
        disk.load(&folder),
        Err(StoreError::Io(ErrorKind::InvalidInput))
    );
    // A pipe nothing writes to: opening it would wait without end.
    #[cfg(unix)]
    {
        let pipe = directory.path().join("pipe.json");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        if made.is_ok_and(|status| status.success()) {
            assert_eq!(
                disk.load(&pipe),
                Err(StoreError::Io(ErrorKind::InvalidInput))
            );
        }
    }
}

#[test]
fn nothing_kept_there_is_missing() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    assert_eq!(Disk::default().load(&path), Err(StoreError::Missing));
}

/// Where a file says which format it is written in.
fn format() -> Place {
    [Step::Key("format".into())].into_iter().collect()
}

#[test]
fn what_is_not_a_project_says_where_and_why() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    fs::write(&path, br#"{"format": 3}"#).unwrap();
    let Err(StoreError::Malformed(fault)) = Disk::default().load(&path) else {
        panic!("a file of another format is not a project");
    };
    assert_eq!((fault.at, fault.why), (format(), Why::Version(3)));
}

#[test]
fn a_file_longer_than_a_project_is_not_read() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    // A length with nothing written under it: the file says it is too long, which is
    // all that is asked of it.
    let long = fs::File::create(&path).unwrap();
    long.set_len(project::MAX_BYTES + 1).unwrap();
    assert_eq!(Disk::default().load(&path), Err(StoreError::TooLarge));
    long.set_len(project::MAX_BYTES).unwrap();
    assert!(matches!(
        Disk::default().load(&path),
        Err(StoreError::Malformed(_))
    ));
}

/// A folder for the editor's own files and a folder with a song in it.
struct Kept {
    _root: TempDir,
    data: std::path::PathBuf,
    song: std::path::PathBuf,
}

fn kept() -> Kept {
    let root = TempDir::new().unwrap();
    let (data, songs) = (root.path().join("data"), root.path().join("songs"));
    fs::create_dir_all(data.join("kits")).unwrap();
    fs::create_dir_all(songs.join("kits")).unwrap();
    Kept {
        song: songs.join("song.json"),
        data,
        _root: root,
    }
}

fn wav(path: &Path, frames: usize) {
    assert_eq!(Disk::default().save_wav(path, &level(frames)), Ok(()));
}

#[test]
fn a_sample_a_song_names_is_the_one_beside_the_song_and_otherwise_the_editors_own() {
    let kept = kept();
    let disk = Disk::new(Some(kept.data.clone()));
    let beside = kept.song.parent().unwrap();
    wav(&kept.data.join("kits/kick.wav"), 10);
    wav(&kept.data.join("kits/snare.wav"), 20);
    wav(&beside.join("kits/kick.wav"), 30);
    let frames = |song: Option<&Path>, named: &str| {
        let sample = disk.sample(song, named);
        sample.map(|sample| sample.frames())
    };

    assert_eq!(frames(Some(&kept.song), "kits/kick.wav"), Ok(30));
    assert_eq!(frames(Some(&kept.song), "kits/snare.wav"), Ok(20));
    assert_eq!(frames(Some(&kept.song), "../data/kits/kick.wav"), Ok(10));
    // A song that has not been kept anywhere has only the editor's own.
    assert_eq!(frames(None, "kits/kick.wav"), Ok(10));
    assert_eq!(
        frames(Some(&kept.song), "kits/tom.wav"),
        Err(StoreError::Missing)
    );
    // And a store with no folder of its own has only what is beside the song.
    let alone = Disk::default().sample(Some(&kept.song), "kits/snare.wav");
    assert_eq!(
        alone.map(|sample| sample.frames()),
        Err(StoreError::Missing)
    );
    // A name that says where its file is from the root is that file, whoever asks.
    let rooted = kept.data.join("kits/snare.wav");
    let rooted = Disk::default().sample(None, rooted.to_str().unwrap());
    assert_eq!(rooted.map(|sample| sample.frames()), Ok(20));
}

#[test]
fn a_file_that_is_not_audio_or_is_longer_than_a_sample_is_not_a_sample() {
    let kept = kept();
    let disk = Disk::new(Some(kept.data.clone()));
    fs::write(kept.data.join("kits/notes.wav"), b"these are not samples").unwrap();
    let read = disk.sample(None, "kits/notes.wav");
    assert!(
        matches!(read, Err(StoreError::Malformed(Undecoded::Unrecognised(_)))),
        "{read:?}"
    );
    let long = fs::File::create(kept.data.join("kits/long.wav")).unwrap();
    long.set_len(MAX_SAMPLE_FILE_BYTES + 1).unwrap();
    let read = disk.sample(None, "kits/long.wav");
    assert_eq!(
        read.map(|sample| sample.frames()),
        Err(StoreError::TooLarge)
    );
}

#[test]
fn audio_saved_as_a_wav_is_the_audio_read_from_it() {
    let kept = kept();
    let path = kept.data.join("kits/tone.wav");
    wav(&path, 480);
    let disk = Disk::new(Some(kept.data.clone()));
    let sample = disk.sample(None, "kits/tone.wav").unwrap();
    assert_eq!(
        (sample.frames(), sample.audio().sample_rate()),
        (480, 48_000)
    );
    assert!(sample.audio().left().iter().all(|&frame| frame == 0.25));
    // Saving again puts the new audio in the place of the old.
    wav(&path, 12);
    assert_eq!(disk.sample(None, "kits/tone.wav").unwrap().frames(), 12);
}

fn bank() -> GrooveBank {
    use cadence_sound::filter_grooves::{FilterGroove, GrooveSlot};
    let mut bank = GrooveBank::empty();
    bank.put(FilterGroove::neutral(GrooveSlot::new(5).unwrap()));
    bank
}

#[test]
fn a_song_on_the_disk_opens_with_the_bank_and_the_samples_it_names() {
    use cadence_model::store::Unread;

    let kept = kept();
    let disk = Disk::new(Some(kept.data.clone()));
    fs::write(kept.data.join("grooves.json"), groove_bank::encode(&bank())).unwrap();
    wav(&kept.song.parent().unwrap().join("kits/kick.wav"), 30);

    let named = GrooveBankRef::new("grooves.json", bank().fingerprint()).unwrap();
    let names_bank = cadence_model::song::Edit::GrooveBank(Some(named));
    let project = bar_of(sampled(&["kits/kick.wav", "kits/tom.wav"]));
    let project = project.edited([names_bank.into()]).unwrap();
    assert_eq!(disk.save(&kept.song, &project), Ok(()));

    let opened = disk.open(&kept.song).unwrap();
    assert_eq!(opened.project, project);
    assert_eq!(opened.grooves, bank());
    let frames: Vec<_> = opened
        .samples
        .iter()
        .map(|(_, sample)| sample.frames())
        .collect();
    assert_eq!(frames, [30]);
    assert!(
        matches!(
            opened.unread.as_slice(),
            [Unread::Sample {
                why: StoreError::Missing,
                ..
            }]
        ),
        "{:?}",
        opened.unread
    );
}

#[test]
fn a_groove_bank_a_song_names_is_read_as_a_groove_banks_file() {
    let kept = kept();
    let disk = Disk::new(Some(kept.data.clone()));
    let named = |path: &str| GrooveBankRef::new(path, bank().fingerprint()).unwrap();
    fs::write(kept.data.join("grooves.json"), groove_bank::encode(&bank())).unwrap();
    fs::write(kept.data.join("other.json"), br#"{"format": 1}"#).unwrap();

    assert_eq!(
        disk.groove_bank(Some(&kept.song), &named("grooves.json")),
        Ok(bank())
    );
    let Err(StoreError::Malformed(fault)) = disk.groove_bank(None, &named("other.json")) else {
        panic!("a file of another format is not a groove bank");
    };
    assert_eq!((fault.at, fault.why), (format(), Why::Version(1)));
    let gone = disk.groove_bank(None, &named("gone.json"));
    assert_eq!(gone, Err(StoreError::Missing));
}
