use super::*;
use cadence_model::store::Why;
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
    assert_eq!(Disk.save(&path, &project), Ok(()));
    assert_eq!(Disk.load(&path), Ok(project));
    // Nothing is left beside it of how it was written.
    assert_eq!(names(&directory), ["song.json"]);
}

#[test]
fn saving_puts_the_whole_project_in_the_place_of_what_was_there() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    fs::write(&path, vec![b'x'; 200_000]).unwrap();
    let project = Project::sketch();
    assert_eq!(Disk.save(&path, &project), Ok(()));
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
    assert_eq!(Disk.save(&path, &Project::sketch()), Ok(()));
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
        Disk.save(&path, &Project::sketch()),
        Err(StoreError::Io(_))
    ));
    assert_eq!(names(&directory), ["song.json"]);
    assert_eq!(fs::read(path.join("kept")).unwrap(), b"kept");

    // And there is nowhere to write beside a name in a directory that is not there.
    let nowhere = directory.path().join("gone").join("song.json");
    assert_eq!(
        Disk.save(&nowhere, &Project::sketch()),
        Err(StoreError::Io(ErrorKind::NotFound))
    );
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
    assert_eq!(Disk.save(&link, &project), Ok(()));
    assert!(fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(Disk.load(&kept), Ok(project));
    assert_eq!(
        fs::metadata(&kept).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn nothing_kept_there_is_missing() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    assert_eq!(Disk.load(&path), Err(StoreError::Missing));
}

#[test]
fn what_is_not_a_project_says_where_and_why() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    fs::write(&path, br#"{"format": 3}"#).unwrap();
    let Err(StoreError::Malformed(fault)) = Disk.load(&path) else {
        panic!("a file of another format is not a project");
    };
    assert_eq!((fault.at.as_str(), fault.why), ("format", Why::Version(3)));
}

#[test]
fn a_file_longer_than_a_project_is_not_read() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("song.json");
    // A length with nothing written under it: the file says it is too long, which is
    // all that is asked of it.
    let long = fs::File::create(&path).unwrap();
    long.set_len(PROJECT_BYTES + 1).unwrap();
    assert_eq!(Disk.load(&path), Err(StoreError::TooLarge));
    long.set_len(PROJECT_BYTES).unwrap();
    assert!(matches!(Disk.load(&path), Err(StoreError::Malformed(_))));
}
