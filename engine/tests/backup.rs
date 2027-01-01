//! Backup, against a small WebDAV server that runs inside the test.

mod common;

use base64::Engine as _;
use common::About;
use kamome_engine::backup::{backup, check_address, test};
use kamome_engine::{scan, Store};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Server {
    files: BTreeMap<String, Vec<u8>>,
    folders: Vec<String>,
    /// Every request, as "METHOD path".
    log: Vec<String>,
    /// Refuse uploads once this many files are held.
    room: Option<usize>,
}

/// Starts the server; it takes the user "ana" with the password
/// "test-pass". Returns its address and what it holds.
fn serve() -> (String, Arc<Mutex<Server>>) {
    let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let address = format!("http://{}", http.server_addr());
    let state = Arc::new(Mutex::new(Server { folders: vec!["/dav".into()], ..Server::default() }));
    let shared = state.clone();
    std::thread::spawn(move || {
        let wanted = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("ana:test-pass"));
        for mut request in http.incoming_requests() {
            let header = |name: &'static str| request.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.to_string());
            let (method, path) = (request.method().to_string().to_uppercase(), request.url().to_string());
            let signed_in = header("Authorization").as_deref() == Some(wanted.as_str());
            let only_new = header("If-None-Match").as_deref() == Some("*");
            let mut body = Vec::new();
            request.as_reader().read_to_end(&mut body).unwrap();
            let mut s = shared.lock().unwrap();
            s.log.push(format!("{method} {path}"));
            let parent = path.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
            let code = if !signed_in {
                401
            } else if method == "MKCOL" {
                if s.folders.contains(&path) {
                    405
                } else if !s.folders.contains(&parent) {
                    409
                } else {
                    s.folders.push(path);
                    201
                }
            } else if method == "PUT" {
                if !s.folders.contains(&parent) {
                    409
                } else if only_new && s.files.contains_key(&path) {
                    412
                } else if s.room.map(|room| s.files.len() >= room).unwrap_or(false) {
                    507
                } else {
                    s.files.insert(path, body);
                    201
                }
            } else {
                400
            };
            drop(s);
            let _ = request.respond(tiny_http::Response::empty(code));
        }
    });
    (address, state)
}

fn library(dir: &Path) -> Store {
    common::jpeg(&dir.join("a.jpg"), 40, 30, [200, 40, 40], &About { taken: Some("2026:07:04 18:30:00"), ..About::default() });
    common::jpeg(&dir.join("b b?.jpg"), 40, 30, [40, 200, 40], &About { taken: Some("2026:07:05 09:00:00"), ..About::default() });
    common::jpeg(&dir.join("c.jpg"), 40, 30, [40, 40, 200], &About { taken: Some("2025:12:24 20:00:00"), ..About::default() });
    let store = Store::open_in_memory().unwrap();
    store.add_folder(dir).unwrap();
    scan(&store, |_| {}).unwrap();
    store
}

#[test]
fn backup_sends_each_photo_once_and_only_adds() {
    let dir = tempfile::tempdir().unwrap();
    let store = library(dir.path());
    let (address, server) = serve();
    let target = store.add_backup_target(&format!("{address}/dav/Photos/"), "ana").unwrap();
    assert_eq!(store.backup_targets().unwrap(), vec![target.clone()]);

    let mut steps = Vec::new();
    let report = backup(&store, &target, "test-pass", |n, of| {
        steps.push((n, of));
        true
    })
    .unwrap();
    assert_eq!((report.sent, report.already, report.failed, report.stopped.clone()), (3, 0, 0, None));
    assert_eq!(steps, vec![(0, 3), (1, 3), (2, 3), (3, 3)]);
    {
        let s = server.lock().unwrap();
        // Filed by year and month; a name with a space and a question
        // mark arrives whole, and each file is the photo byte for byte.
        let names: Vec<&str> = s.files.keys().map(|k| k.as_str()).collect();
        assert_eq!(names, vec!["/dav/Photos/2025/2025-12/c.jpg", "/dav/Photos/2026/2026-07/a.jpg", "/dav/Photos/2026/2026-07/b%20b%3F.jpg"]);
        assert_eq!(s.files["/dav/Photos/2026/2026-07/a.jpg"], std::fs::read(dir.path().join("a.jpg")).unwrap());
        // Only folders made and files put: nothing read back or deleted.
        assert!(s.log.iter().all(|l| l.starts_with("MKCOL ") || l.starts_with("PUT ")), "{:?}", s.log);
    }

    // Again: nothing to send, and the server is not even asked.
    let asked = server.lock().unwrap().log.len();
    let report = backup(&store, &target, "test-pass", |_, _| true).unwrap();
    assert_eq!((report.sent, report.already), (0, 3));
    assert_eq!(server.lock().unwrap().log.len(), asked);

    // A photo removed from the library stays on the server; a new one and
    // a copy of an old one: only the new one is sent.
    std::fs::remove_file(dir.path().join("c.jpg")).unwrap();
    std::fs::copy(dir.path().join("a.jpg"), dir.path().join("a copy.jpg")).unwrap();
    common::jpeg(&dir.path().join("d.jpg"), 40, 30, [9, 9, 9], &About { taken: Some("2026:08:01 10:00:00"), ..About::default() });
    scan(&store, |_| {}).unwrap();
    let report = backup(&store, &target, "test-pass", |_, _| true).unwrap();
    assert_eq!((report.sent, report.failed, report.stopped), (1, 0, None));
    let s = server.lock().unwrap();
    assert_eq!(s.files.len(), 4);
    assert!(s.files.contains_key("/dav/Photos/2025/2025-12/c.jpg") && s.files.contains_key("/dav/Photos/2026/2026-08/d.jpg"));
}

#[test]
fn backup_never_writes_over_a_file_on_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let store = library(dir.path());
    let (address, server) = serve();
    // Someone else's a.jpg is already there.
    {
        let mut s = server.lock().unwrap();
        for folder in ["/dav/Photos", "/dav/Photos/2026", "/dav/Photos/2026/2026-07"] {
            s.folders.push(folder.into());
        }
        s.files.insert("/dav/Photos/2026/2026-07/a.jpg".into(), b"theirs".to_vec());
    }
    let target = store.add_backup_target(&format!("{address}/dav/Photos"), "ana").unwrap();
    let report = backup(&store, &target, "test-pass", |_, _| true).unwrap();
    assert_eq!((report.sent, report.failed, report.stopped), (3, 0, None));
    let s = server.lock().unwrap();
    assert_eq!(s.files["/dav/Photos/2026/2026-07/a.jpg"], b"theirs");
    let second = s.files.keys().find(|k| k.contains("a%20(")).expect("sent under a second name");
    assert_eq!(s.files[second], std::fs::read(dir.path().join("a.jpg")).unwrap());
}

#[test]
fn backup_stops_cleanly_and_carries_on_next_time() {
    let dir = tempfile::tempdir().unwrap();
    let store = library(dir.path());
    let (address, server) = serve();
    let target = store.add_backup_target(&format!("{address}/dav/Photos"), "ana").unwrap();

    // A wrong password: said so, nothing sent, nothing recorded.
    assert!(test(&target, "wrong-pass").is_err());
    let report = backup(&store, &target, "wrong-pass", |_, _| true).unwrap();
    assert_eq!(report.sent, 0);
    assert!(report.stopped.unwrap().contains("password"));
    assert!(server.lock().unwrap().files.is_empty());

    // The server fills up after two photos.
    server.lock().unwrap().room = Some(2);
    test(&target, "test-pass").unwrap();
    let report = backup(&store, &target, "test-pass", |_, _| true).unwrap();
    assert_eq!(report.sent, 2);
    assert!(report.stopped.unwrap().contains("space"));

    // Stopped by the person before the last one; then finished.
    server.lock().unwrap().room = None;
    let report = backup(&store, &target, "test-pass", |_, _| false).unwrap();
    assert_eq!((report.sent, report.already, report.stopped.as_deref()), (0, 2, Some("stopped")));
    let report = backup(&store, &target, "test-pass", |_, _| true).unwrap();
    assert_eq!((report.sent, report.already, report.stopped), (1, 2, None));
    assert_eq!(server.lock().unwrap().files.len(), 3);

    // A server that is not there.
    let gone = store.add_backup_target("http://127.0.0.1:9/dav", "ana").unwrap();
    let report = backup(&store, &gone, "test-pass", |_, _| true).unwrap();
    assert!(report.stopped.unwrap().contains("reached"));

    // Forgetting a server leaves what it holds alone.
    store.remove_backup_target(target.id).unwrap();
    assert_eq!(server.lock().unwrap().files.len(), 3);
}

#[test]
fn only_encrypted_addresses_are_taken() {
    assert!(check_address("https://cloud.example.com/remote.php/dav/files/ana/Photos").is_ok());
    assert!(check_address("http://127.0.0.1:8080/dav").is_ok());
    assert!(check_address("http://cloud.example.com/dav").is_err());
    assert!(check_address("ftp://cloud.example.com/dav").is_err());
    assert!(check_address("https://ana:secret@cloud.example.com/dav").is_err());
    assert!(check_address("cloud").is_err());
    let store = Store::open_in_memory().unwrap();
    assert!(store.add_backup_target("http://cloud.example.com/dav", "ana").is_err());
    assert!(store.add_backup_target("https://cloud.example.com/dav", " ").is_err());
    store.add_backup_target("https://cloud.example.com/dav", "ana").unwrap();
    assert!(store.add_backup_target("https://cloud.example.com/dav/", "ana").is_err());
}
