//! End-to-end tests of the library: folders of made-up photos are scanned
//! and then asked about.

mod common;

use chrono::NaiveDate;
use common::{jpeg, mp4, png, About};
use kamome_engine::{meta, scan, thumbnail, Error, Filter, Kind, Store};
use std::path::Path;

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn wall(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
    day(y, m, d).and_hms_opt(h, min, 0).unwrap().and_utc().timestamp()
}

fn taken(when: &'static str) -> About {
    About { taken: Some(when), ..About::default() }
}

/// A small library: a trip in 2024, two days in 2026, a video, a
/// screenshot with no details, and things that are not photos.
fn sample(root: &Path) {
    let phone = About { make: Some("Apple"), model: Some("iPhone 15"), ..About::default() };
    jpeg(&root.join("2024/lake-1.jpg"), 64, 48, [20, 90, 160], &About { taken: Some("2024:07:04 10:00:00"), place: Some((44.7631, -85.6206)), ..phone.clone() });
    jpeg(&root.join("2024/lake-2.jpg"), 64, 48, [30, 100, 170], &About { taken: Some("2024:07:04 10:20:00"), ..phone.clone() });
    jpeg(&root.join("2024/lake-3.jpg"), 64, 48, [40, 110, 180], &About { taken: Some("2024:07:05 09:00:00"), ..phone.clone() });
    jpeg(&root.join("2026/party.jpg"), 48, 64, [200, 60, 60], &About { taken: Some("2026:07:04 18:30:00"), orientation: Some(6), make: Some("Canon"), model: Some("Canon EOS R6"), ..About::default() });
    jpeg(&root.join("2026/garden.jpg"), 64, 48, [60, 160, 60], &taken("2026:05:01 08:00:00"));
    mp4(&root.join("2026/clip.mp4"), 1_782_000_000);
    png(&root.join("Screenshot.png"), 40, 30);
    std::fs::write(root.join("notes.txt"), "not a photo").unwrap();
    jpeg(&root.join(".trash/deleted.jpg"), 16, 16, [0, 0, 0], &taken("2026:01:01 00:00:00"));
}

fn library(root: &Path) -> Store {
    sample(root);
    let store = Store::open_in_memory().unwrap();
    store.add_folder(root).unwrap();
    scan(&store, |_| {}).unwrap();
    store
}

#[test]
fn a_folder_is_scanned_and_its_photos_are_dated() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    sample(dir.path());
    store.add_folder(dir.path()).unwrap();
    let mut told = 0;
    let report = scan(&store, |n| told = n).unwrap();
    // Seven photos and videos; the text file and the hidden folder are passed over.
    assert_eq!((report.added, report.changed, report.unchanged, report.missing, report.unreadable), (7, 0, 0, 0, 0));
    assert_eq!(told, 7);
    assert_eq!(store.count().unwrap(), 7);

    let all = store.photos(&Filter::default()).unwrap();
    let by_name = |name: &str| all.iter().find(|p| p.name == name).unwrap();
    let lake = by_name("lake-1.jpg");
    assert_eq!((lake.taken, lake.taken_from.as_str()), (wall(2024, 7, 4, 10, 0), "exif"));
    assert_eq!((lake.width, lake.height, lake.orientation), (64, 48, 1));
    assert_eq!(lake.camera, "Apple iPhone 15");
    let (lat, lon) = (lake.lat.unwrap(), lake.lon.unwrap());
    assert!((lat - 44.7631).abs() < 0.001 && (lon + 85.6206).abs() < 0.001, "{lat} {lon}");
    assert_eq!(by_name("lake-2.jpg").lat, None);
    let party = by_name("party.jpg");
    assert_eq!((party.orientation, party.camera.as_str()), (6, "Canon EOS R6"));
    // A video says when it was made; a screenshot says nothing, so its file date is used.
    let clip = by_name("clip.mp4");
    assert_eq!((clip.kind, clip.taken_from.as_str()), (Kind::Video, "video"));
    assert_eq!(clip.taken, meta::wall_clock(1_782_000_000));
    assert_eq!(by_name("Screenshot.png").taken_from, "file");
    assert_eq!((by_name("Screenshot.png").width, by_name("Screenshot.png").height), (40, 30));

    // A second scan opens nothing and changes nothing.
    let again = scan(&store, |_| {}).unwrap();
    assert_eq!((again.added, again.changed, again.unchanged, again.missing), (0, 0, 7, 0));

    // Nothing in the folder was written to.
    let mut names: Vec<String> = walk(dir.path());
    names.sort();
    assert_eq!(names, vec![".trash/deleted.jpg", "2024/lake-1.jpg", "2024/lake-2.jpg", "2024/lake-3.jpg", "2026/clip.mp4", "2026/garden.jpg", "2026/party.jpg", "Screenshot.png", "notes.txt"]);
}

fn walk(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                todo.push(path);
            } else {
                out.push(path.strip_prefix(root).unwrap().to_str().unwrap().to_string());
            }
        }
    }
    out
}

#[test]
fn photos_are_listed_by_when_they_were_taken() {
    let dir = tempfile::tempdir().unwrap();
    let store = library(dir.path());
    let names = |filter: &Filter| -> Vec<String> { store.photos(filter).unwrap().into_iter().map(|p| p.name).collect() };

    let in_2024 = Filter { from: Some(day(2024, 1, 1)), to: Some(day(2024, 12, 31)), ..Filter::default() };
    assert_eq!(names(&in_2024), vec!["lake-3.jpg", "lake-2.jpg", "lake-1.jpg"], "newest first");
    let one_day = Filter { from: Some(day(2024, 7, 4)), to: Some(day(2024, 7, 4)), ..Filter::default() };
    assert_eq!(names(&one_day), vec!["lake-2.jpg", "lake-1.jpg"]);
    assert_eq!(names(&Filter { kind: Some(Kind::Video), ..Filter::default() }), vec!["clip.mp4"]);
    assert_eq!(names(&Filter { limit: 2, offset: 1, ..in_2024.clone() }), vec!["lake-2.jpg", "lake-1.jpg"]);

    // Words are looked for in names and cameras; every word must match.
    assert_eq!(names(&Filter { text: "LAKE".into(), ..Filter::default() }).len(), 3);
    assert_eq!(names(&Filter { text: "canon".into(), ..Filter::default() }), vec!["party.jpg"]);
    assert_eq!(names(&Filter { text: "iphone lake-2".into(), ..Filter::default() }), vec!["lake-2.jpg"]);
    assert!(names(&Filter { text: "lake canon".into(), ..Filter::default() }).is_empty());
    // % and _ mean themselves.
    assert!(names(&Filter { text: "%".into(), ..Filter::default() }).is_empty());
    assert!(names(&Filter { text: "lake_1".into(), ..Filter::default() }).is_empty());

    let years = store.years().unwrap();
    let counts: Vec<(i32, u32)> = years.iter().map(|(y, n, _)| (*y, *n)).collect();
    // The screenshot is dated today by its file, so it is in this year, whichever that is.
    assert!(counts.contains(&(2024, 3)), "{counts:?}");
    assert!(counts.iter().any(|(y, n)| *y == 2026 && *n >= 3));
    let months: Vec<(u32, u32)> = store.months(2024).unwrap().into_iter().map(|(m, n, _)| (m, n)).collect();
    assert_eq!(months, vec![(7, 3)]);
}

#[test]
fn favourites_hidden_photos_and_albums() {
    let dir = tempfile::tempdir().unwrap();
    let store = library(dir.path());
    let id = |name: &str| store.photos(&Filter { text: name.into(), ..Filter::default() }).unwrap()[0].id;
    let (lake1, lake2, party) = (id("lake-1"), id("lake-2"), id("party"));

    store.set_favorite(lake2, true).unwrap();
    let favourites = store.photos(&Filter { favorites: true, ..Filter::default() }).unwrap();
    assert_eq!(favourites.iter().map(|p| p.id).collect::<Vec<_>>(), vec![lake2]);
    // A favourite is the cover of its year.
    assert_eq!(store.years().unwrap().into_iter().find(|y| y.0 == 2024).unwrap().2, lake2);

    store.set_hidden(party, true).unwrap();
    assert_eq!(store.count().unwrap(), 6);
    assert!(store.photos(&Filter::default()).unwrap().iter().all(|p| p.id != party));
    assert_eq!(store.photos(&Filter { hidden: true, ..Filter::default() }).unwrap().len(), 1);
    store.set_hidden(party, false).unwrap();

    let trip = store.create_album("  Lake trip ").unwrap();
    assert_eq!(trip.name, "Lake trip");
    assert!(store.create_album("lake TRIP").is_err(), "the same name in other letters is the same name");
    assert!(store.create_album("   ").is_err());
    assert!(store.create_album("bad\nname").is_err());
    store.add_to_album(trip.id, &[lake1, lake2, lake1, 99_999]).unwrap();
    let albums = store.albums().unwrap();
    assert_eq!((albums.len(), albums[0].count, albums[0].cover), (1, 2, Some(lake2)));
    let inside = store.photos(&Filter { album: Some(trip.id), ..Filter::default() }).unwrap();
    assert_eq!(inside.iter().map(|p| p.id).collect::<Vec<_>>(), vec![lake2, lake1]);
    // An album's name finds its photos.
    assert_eq!(store.photos(&Filter { text: "trip".into(), ..Filter::default() }).unwrap().len(), 2);
    assert!(store.add_to_album(12_345, &[lake1]).is_err());

    store.remove_from_album(trip.id, &[lake1]).unwrap();
    assert_eq!(store.albums().unwrap()[0].count, 1);
    let other = store.create_album("Other").unwrap();
    assert!(store.rename_album(other.id, "Lake Trip").is_err());
    store.rename_album(other.id, "Best of").unwrap();
    assert_eq!(store.albums().unwrap().iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["Best of", "Lake trip"]);
    // Deleting an album deletes no photo.
    store.delete_album(trip.id).unwrap();
    assert_eq!(store.albums().unwrap().len(), 1);
    assert_eq!(store.count().unwrap(), 7);
    assert!(dir.path().join("2024/lake-2.jpg").is_file());
}

#[test]
fn memories_and_events() {
    let dir = tempfile::tempdir().unwrap();
    let store = library(dir.path());
    // On the 4th of July 2027: the party a year before, the lake three years before.
    let memories = store.memories(day(2027, 7, 4)).unwrap();
    let seen: Vec<(i32, i32, usize)> = memories.iter().map(|m| (m.year, m.years_ago, m.photos.len())).collect();
    assert_eq!(seen, vec![(2026, 1, 1), (2024, 3, 2)]);
    assert!(store.memories(day(2027, 3, 3)).unwrap().is_empty());
    // This year's photos are not memories yet.
    assert!(store.memories(day(2026, 7, 4)).unwrap().iter().all(|m| m.year == 2024));

    // The two lake days are one event: the gap overnight is under a day.
    let in_2024 = Filter { from: Some(day(2024, 1, 1)), to: Some(day(2024, 12, 31)), ..Filter::default() };
    let events = store.events(&in_2024, 24).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!((events[0].first, events[0].last, events[0].count), (day(2024, 7, 4), day(2024, 7, 5), 3));
    // With a shorter gap, they are two.
    let events = store.events(&in_2024, 8).unwrap();
    assert_eq!(events.iter().map(|e| (e.first, e.count)).collect::<Vec<_>>(), vec![(day(2024, 7, 5), 1), (day(2024, 7, 4), 2)]);
    assert_eq!(events[1].covers.len(), 2);
}

#[test]
fn moved_changed_missing_and_copied_files() {
    let dir = tempfile::tempdir().unwrap();
    let store = library(dir.path());
    let id = |name: &str| store.photos(&Filter { text: name.into(), ..Filter::default() }).unwrap().first().map(|p| p.id);
    let lake1 = id("lake-1").unwrap();
    store.set_favorite(lake1, true).unwrap();
    let album = store.create_album("Keep").unwrap();
    store.add_to_album(album.id, &[lake1]).unwrap();

    // Renamed and moved to another folder: it is the same photo.
    std::fs::create_dir_all(dir.path().join("sorted")).unwrap();
    std::fs::rename(dir.path().join("2024/lake-1.jpg"), dir.path().join("sorted/the-lake.jpg")).unwrap();
    let r = scan(&store, |_| {}).unwrap();
    assert_eq!((r.added, r.changed, r.unchanged, r.missing), (0, 0, 7, 0), "{r:?}");
    assert_eq!(id("the-lake"), Some(lake1), "it keeps its number");
    let moved = store.photo(lake1).unwrap().unwrap();
    assert!(moved.favorite && moved.path.ends_with("sorted/the-lake.jpg"));
    assert_eq!(store.albums().unwrap()[0].count, 1);
    assert_eq!(store.count().unwrap(), 7);
    let r = scan(&store, |_| {}).unwrap();
    assert_eq!((r.added, r.changed, r.unchanged, r.missing), (0, 0, 7, 0));

    // Deleted from the folder: gone from the lists. Put back: it returns, as it was.
    let garden = id("garden").unwrap();
    store.add_to_album(album.id, &[garden]).unwrap();
    let kept = std::fs::read(dir.path().join("2026/garden.jpg")).unwrap();
    std::fs::remove_file(dir.path().join("2026/garden.jpg")).unwrap();
    assert_eq!(scan(&store, |_| {}).unwrap().missing, 1);
    assert_eq!((store.count().unwrap(), id("garden"), store.albums().unwrap()[0].count), (6, None, 1));
    assert!(store.photo(garden).unwrap().is_none());
    std::fs::write(dir.path().join("2026/garden.jpg"), kept).unwrap();
    scan(&store, |_| {}).unwrap();
    assert_eq!((id("garden"), store.albums().unwrap()[0].count), (Some(garden), 2));

    // Edited in place: read again, under the same number.
    let party = id("party").unwrap();
    jpeg(&dir.path().join("2026/party.jpg"), 80, 60, [1, 2, 3], &About { taken: Some("2026:07:04 19:00:00"), ..About::default() });
    let r = scan(&store, |_| {}).unwrap();
    assert_eq!((r.added, r.changed), (0, 1));
    let edited = store.photo(party).unwrap().unwrap();
    assert_eq!((edited.width, edited.taken, edited.orientation), (80, wall(2026, 7, 4, 19, 0), 1));

    // A copy is a second photo, and is reported as a duplicate.
    assert!(store.duplicates().unwrap().is_empty());
    std::fs::copy(dir.path().join("2024/lake-2.jpg"), dir.path().join("sorted/copy.jpg")).unwrap();
    assert_eq!(scan(&store, |_| {}).unwrap().added, 1);
    let copies = store.duplicates().unwrap();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["lake-2.jpg", "copy.jpg"]);
}

#[test]
fn folders_are_kept_apart_and_can_be_removed() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    jpeg(&a.path().join("one.jpg"), 16, 16, [1, 1, 1], &taken("2025:01:01 10:00:00"));
    jpeg(&b.path().join("two.jpg"), 16, 16, [2, 2, 2], &taken("2025:01:02 10:00:00"));
    let store = Store::open_in_memory().unwrap();
    let first = store.add_folder(a.path()).unwrap();
    store.add_folder(b.path()).unwrap();
    // The same folder again is the same folder; one inside another is refused.
    assert_eq!(store.add_folder(a.path()).unwrap().id, first.id);
    std::fs::create_dir_all(a.path().join("inner")).unwrap();
    assert!(store.add_folder(&a.path().join("inner")).is_err());
    assert!(store.add_folder(&a.path().join("no-such-folder")).is_err());
    assert!(store.add_folder(&a.path().join("one.jpg")).is_err());
    scan(&store, |_| {}).unwrap();
    assert_eq!(store.count().unwrap(), 2);

    // A folder that cannot be reached is not treated as emptied.
    let gone = b.path().to_path_buf();
    drop(b);
    let r = scan(&store, |_| {}).unwrap();
    assert_eq!((r.missing, r.unreadable), (0, 1));
    assert_eq!(store.count().unwrap(), 2);

    store.remove_folder(first.id).unwrap();
    assert_eq!(store.count().unwrap(), 1);
    assert!(a.path().join("one.jpg").is_file(), "removing a folder from the library deletes nothing");
    assert_eq!(store.folders().unwrap().len(), 1);
    assert!(!gone.exists());
}

#[cfg(unix)]
#[test]
fn links_are_not_followed_out_of_the_folder() {
    let (inside, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    jpeg(&inside.path().join("mine.jpg"), 16, 16, [1, 1, 1], &taken("2025:01:01 10:00:00"));
    jpeg(&outside.path().join("elsewhere.jpg"), 16, 16, [2, 2, 2], &taken("2025:01:02 10:00:00"));
    std::os::unix::fs::symlink(outside.path(), inside.path().join("link-to-folder")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("elsewhere.jpg"), inside.path().join("link.jpg")).unwrap();
    let store = Store::open_in_memory().unwrap();
    store.add_folder(inside.path()).unwrap();
    scan(&store, |_| {}).unwrap();
    let names: Vec<String> = store.photos(&Filter::default()).unwrap().into_iter().map(|p| p.name).collect();
    assert_eq!(names, vec!["mine.jpg"]);
}

#[test]
fn thumbnails_are_made_upright_and_kept() {
    let (dir, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let store = library(dir.path());
    let get = |name: &str| store.photos(&Filter { text: name.into(), ..Filter::default() }).unwrap().remove(0);

    // 64 by 48, asked for at 32: it fits in 32 and keeps its shape.
    let lake = get("lake-1");
    let small = thumbnail(cache.path(), &lake, 32).unwrap();
    assert!(small.starts_with(cache.path()), "thumbnails go in the cache, not beside the photo");
    assert_eq!(image::image_dimensions(&small).unwrap(), (32, 24));

    // The party photo was taken with the camera on its side: stored 48 by
    // 64 with its bright strip on top, it is shown turned, strip on the right.
    let party = get("party");
    let turned = thumbnail(cache.path(), &party, 64).unwrap();
    let image = image::open(&turned).unwrap().to_rgb8();
    assert_eq!(image.dimensions(), (64, 48));
    let bright = |x, y| image.get_pixel(x, y).0.iter().all(|c| *c > 200);
    assert!(bright(60, 24) && !bright(4, 24), "the strip is on the right");

    // Asked again, the same file is handed back and not made again.
    let stamp = std::fs::metadata(&small).unwrap().modified().unwrap();
    assert_eq!(thumbnail(cache.path(), &lake, 32).unwrap(), small);
    assert_eq!(std::fs::metadata(&small).unwrap().modified().unwrap(), stamp);

    // Something that is only named like a video, and a file that is not
    // really a picture, both fail cleanly.
    assert!(matches!(thumbnail(cache.path(), &get("clip"), 64), Err(Error::Unsupported(_))));
    std::fs::write(dir.path().join("broken.jpg"), b"this is not a picture").unwrap();
    scan(&store, |_| {}).unwrap();
    assert!(thumbnail(cache.path(), &get("broken"), 64).is_err());
    // Nothing was written into the photo folder.
    let mut names = walk(dir.path());
    names.sort();
    assert_eq!(names.len(), 10, "{names:?}");
    assert!(names.iter().all(|n| !n.contains(".part")));
}

/// HEIC is the iPhone's usual format. The two test photos were made from
/// the same kind of made-up picture as the others; one was "taken" with
/// the camera on its side.
#[cfg(feature = "heic")]
#[test]
fn heic_photos_are_read_and_shown_upright() {
    let (dir, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    std::fs::copy(fixtures.join("upright.heic"), dir.path().join("IMG_1001.HEIC")).unwrap();
    std::fs::copy(fixtures.join("sideways.heic"), dir.path().join("IMG_1002.heic")).unwrap();
    let store = Store::open_in_memory().unwrap();
    store.add_folder(dir.path()).unwrap();
    assert_eq!(scan(&store, |_| {}).unwrap().added, 2);
    let get = |name: &str| store.photos(&Filter { text: name.into(), ..Filter::default() }).unwrap().remove(0);

    let flat = get("IMG_1001");
    assert_eq!((flat.taken, flat.taken_from.as_str()), (wall(2026, 8, 15, 14, 5), "exif"));
    assert_eq!(flat.camera, "Apple iPhone 15");
    assert!((flat.lat.unwrap() - 41.8781).abs() < 0.001 && (flat.lon.unwrap() + 87.6298).abs() < 0.001);
    assert_eq!((flat.width, flat.height, flat.orientation), (64, 48, 1));
    let small = thumbnail(cache.path(), &flat, 32).unwrap();
    let image = image::open(&small).unwrap().to_rgb8();
    assert_eq!(image.dimensions(), (32, 24));
    let bright = |image: &image::RgbImage, x, y| image.get_pixel(x, y).0.iter().all(|c| *c > 180);
    assert!(bright(&image, 16, 2) && !bright(&image, 16, 20), "the strip is along the top");

    // Taken sideways: it is as tall as the other is wide, and it is turned
    // once, not twice. The strip ends up on the right.
    let side = get("IMG_1002");
    assert_eq!((side.width, side.height, side.orientation), (48, 64, 1));
    let turned = thumbnail(cache.path(), &side, 64).unwrap();
    let image = image::open(&turned).unwrap().to_rgb8();
    assert_eq!(image.dimensions(), (48, 64));
    assert!(bright(&image, 44, 32) && !bright(&image, 4, 32), "the strip is on the right");

    // Something that is only named like a HEIC photo fails cleanly.
    std::fs::write(dir.path().join("fake.heic"), b"not a picture at all").unwrap();
    scan(&store, |_| {}).unwrap();
    assert!(matches!(thumbnail(cache.path(), &get("fake"), 64), Err(Error::Unsupported(_))));
}

/// A video's thumbnail is a frame from it. This needs the ffmpeg program,
/// both to make the test video and to read it; without it the test says so
/// and passes.
#[test]
fn a_video_gets_a_frame_as_its_thumbnail() {
    use std::process::{Command, Stdio};
    let (dir, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let clip = dir.path().join("holiday.mp4");
    let made = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=c=red:s=320x240:d=2:r=10", "-c:v", "mpeg4", "-y"])
        .arg(&clip)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if !made.map(|s| s.success()).unwrap_or(false) {
        eprintln!("ffmpeg is not installed here: the video thumbnail was not tested");
        return;
    }
    let store = Store::open_in_memory().unwrap();
    store.add_folder(dir.path()).unwrap();
    scan(&store, |_| {}).unwrap();
    let video = store.photos(&Filter::default()).unwrap().remove(0);
    assert_eq!(video.kind, Kind::Video);
    let frame = thumbnail(cache.path(), &video, 128).unwrap();
    let image = image::open(&frame).unwrap().to_rgb8();
    assert_eq!(image.dimensions(), (128, 96));
    let [r, g, b] = image.get_pixel(64, 48).0;
    assert!(r > 180 && g < 80 && b < 80, "a red frame: {r} {g} {b}");
    // Only the video itself is in its folder.
    assert_eq!(walk(dir.path()), vec!["holiday.mp4"]);
}

/// A photo with coordinates gets the name of the nearest town, which can
/// be searched for and listed. A library from before place names gets them
/// at its next scan.
#[test]
fn photos_get_place_names() {
    let dir = tempfile::tempdir().unwrap();
    let chicago = About { taken: Some("2026:07:04 18:30:00"), place: Some((41.8827, -87.6233)), ..About::default() };
    let paris = About { taken: Some("2026:05:01 09:00:00"), place: Some((48.8584, 2.2945)), ..About::default() };
    common::jpeg(&dir.path().join("bean.jpg"), 40, 30, [200, 40, 40], &chicago);
    common::jpeg(&dir.path().join("river.jpg"), 40, 30, [200, 40, 40], &chicago);
    common::jpeg(&dir.path().join("tower.jpg"), 40, 30, [40, 40, 200], &paris);
    common::jpeg(&dir.path().join("nowhere.jpg"), 40, 30, [40, 200, 40], &About::default());
    let db = tempfile::tempdir().unwrap();
    let file = db.path().join("library.db");
    let store = Store::open(&file).unwrap();
    store.add_folder(dir.path()).unwrap();
    scan(&store, |_| {}).unwrap();

    let places = store.places().unwrap();
    assert_eq!(places.len(), 2);
    assert!(places[0].0.starts_with("Chicago") && places[0].1 == 2, "{places:?}");
    assert!(places[1].0.ends_with(", FR") && places[1].1 == 1, "{places:?}");
    let found = store.photos(&Filter { text: "chicago".into(), ..Filter::default() }).unwrap();
    assert_eq!(found.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["river.jpg", "bean.jpg"]);
    let all = store.photos(&Filter::default()).unwrap();
    assert_eq!(all.iter().find(|p| p.name == "nowhere.jpg").unwrap().place, "");

    // As if recorded by the version before place names: the next scan
    // fills them in, though no file changed.
    drop(store);
    let raw = rusqlite::Connection::open(&file).unwrap();
    raw.execute("UPDATE photo SET place=''", []).unwrap();
    drop(raw);
    let store = Store::open(&file).unwrap();
    assert!(store.places().unwrap().is_empty());
    let report = scan(&store, |_| {}).unwrap();
    assert_eq!((report.added, report.changed, report.unchanged), (0, 0, 4));
    assert_eq!(store.places().unwrap().len(), 2);
}
