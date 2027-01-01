mod common;

use common::About;
use kamome_engine::import::{import, sources};
use kamome_engine::{scan, Filter, Store};
use std::collections::BTreeMap;
use std::path::Path;

/// Every file under a folder with its contents, to show nothing changed.
fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| (e.path().strip_prefix(dir).unwrap().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap()))
        .collect()
}

fn phone(dir: &Path) {
    let roll = dir.join("DCIM/100APPLE");
    std::fs::create_dir_all(&roll).unwrap();
    common::jpeg(&roll.join("IMG_0001.JPG"), 40, 30, [200, 40, 40], &About { taken: Some("2026:07:04 18:30:00"), ..About::default() });
    common::jpeg(&roll.join("IMG_0002.JPG"), 40, 30, [40, 200, 40], &About { taken: Some("2026:07:05 09:00:00"), ..About::default() });
    common::jpeg(&roll.join("IMG_0003.JPG"), 40, 30, [40, 40, 200], &About { taken: Some("2025:12:24 20:00:00"), ..About::default() });
    std::fs::write(roll.join("notes.txt"), "not a photo").unwrap();
}

#[test]
fn import_copies_what_is_new_and_leaves_the_phone_alone() {
    let (device, library) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    phone(device.path());
    let before = snapshot(device.path());
    let store = Store::open_in_memory().unwrap();
    store.add_folder(library.path()).unwrap();

    let mut seen = Vec::new();
    let report = import(&store, &device.path().join("DCIM"), library.path(), |n, of| seen.push((n, of))).unwrap();
    assert_eq!((report.copied, report.already, report.failed), (3, 0, 0));
    assert_eq!(seen, vec![(1, 3), (2, 3), (3, 3)]);
    // Filed by year and month, and recorded.
    let here: Vec<String> = snapshot(library.path()).into_keys().collect();
    assert_eq!(here, vec!["2025/2025-12/IMG_0003.JPG", "2026/2026-07/IMG_0001.JPG", "2026/2026-07/IMG_0002.JPG"]);
    assert_eq!(store.count().unwrap(), 3);
    // Each copy is the same as its original.
    assert_eq!(snapshot(library.path())["2026/2026-07/IMG_0001.JPG"], before["DCIM/100APPLE/IMG_0001.JPG"]);

    // Again, with one new photo: only that one comes.
    common::jpeg(&device.path().join("DCIM/100APPLE/IMG_0004.JPG"), 40, 30, [9, 9, 9], &About { taken: Some("2026:07:06 10:00:00"), ..About::default() });
    let before = snapshot(device.path());
    let report = import(&store, &device.path().join("DCIM"), library.path(), |_, _| {}).unwrap();
    assert_eq!((report.copied, report.already, report.failed), (1, 3, 0));
    assert_eq!(store.count().unwrap(), 4);

    // A photo removed from the library on purpose does not come back.
    std::fs::remove_file(library.path().join("2026/2026-07/IMG_0002.JPG")).unwrap();
    scan(&store, |_| {}).unwrap();
    let report = import(&store, &device.path().join("DCIM"), library.path(), |_, _| {}).unwrap();
    assert_eq!((report.copied, report.already), (0, 4));
    assert!(!library.path().join("2026/2026-07/IMG_0002.JPG").exists());

    // Nothing on the phone changed, and no part files are left behind.
    assert_eq!(snapshot(device.path()), before);
    assert!(snapshot(library.path()).keys().all(|k| !k.contains(".part")));
}

#[test]
fn import_never_writes_over_a_photo_with_the_same_name() {
    let (device, library) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    // Two phones both have an IMG_0001.JPG, taken the same month.
    let mine = About { taken: Some("2026:07:04 18:30:00"), ..About::default() };
    std::fs::create_dir_all(library.path().join("2026/2026-07")).unwrap();
    common::jpeg(&library.path().join("2026/2026-07/IMG_0001.JPG"), 40, 30, [1, 2, 3], &mine);
    let kept = std::fs::read(library.path().join("2026/2026-07/IMG_0001.JPG")).unwrap();
    std::fs::create_dir_all(device.path().join("DCIM")).unwrap();
    common::jpeg(&device.path().join("DCIM/IMG_0001.JPG"), 40, 30, [250, 250, 0], &mine);
    // And the same picture twice on the phone.
    std::fs::copy(device.path().join("DCIM/IMG_0001.JPG"), device.path().join("DCIM/copy.jpg")).unwrap();

    let store = Store::open_in_memory().unwrap();
    store.add_folder(library.path()).unwrap();
    scan(&store, |_| {}).unwrap();
    let report = import(&store, &device.path().join("DCIM"), library.path(), |_, _| {}).unwrap();
    assert_eq!((report.copied, report.already, report.failed), (1, 1, 0));
    let here = snapshot(library.path());
    assert_eq!(here.keys().cloned().collect::<Vec<_>>(), vec!["2026/2026-07/IMG_0001 (2).JPG", "2026/2026-07/IMG_0001.JPG"]);
    assert_eq!(here["2026/2026-07/IMG_0001.JPG"], kept);
    assert_eq!(store.photos(&Filter::default()).unwrap().len(), 2);
}

#[test]
fn import_refuses_folders_that_make_no_sense() {
    let (device, library, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    phone(device.path());
    let store = Store::open_in_memory().unwrap();
    store.add_folder(library.path()).unwrap();
    // Into a folder that is not in the library.
    assert!(import(&store, device.path(), other.path(), |_, _| {}).is_err());
    // From the library into itself, and from a folder that is not there.
    assert!(import(&store, library.path(), library.path(), |_, _| {}).is_err());
    assert!(import(&store, &device.path().join("gone"), library.path(), |_, _| {}).is_err());
    assert!(snapshot(other.path()).is_empty() && snapshot(library.path()).is_empty());
}

#[test]
fn plugged_in_phones_and_cards_are_found() {
    let mounts = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(mounts.path().join("gphoto2:host=Apple_Inc._iPhone_00008110001A2B3C4D5E/DCIM/100APPLE")).unwrap();
    std::fs::create_dir_all(mounts.path().join("mtp:host=Google_Pixel_8_37120FDJH000AB/Internal shared storage/DCIM")).unwrap();
    std::fs::create_dir_all(mounts.path().join("USB STICK/documents")).unwrap();
    let found = sources(&[mounts.path().to_path_buf(), mounts.path().join("not there")]);
    let names: Vec<&str> = found.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["Apple Inc. iPhone", "Google Pixel 8"]);
    assert!(found[1].path.ends_with("Internal shared storage/DCIM"));
}
