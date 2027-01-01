//! A tiny WebDAV server for trying backup without a real one. It runs on
//! this computer only, keeps what it is sent in a folder, and takes the
//! user "ana" with the password "test-pass".
//!
//!   cargo run --example test_webdav -- /tmp/kamome-backup-test
//!
//! It prints the address to give Kamome. Not for real use.

use base64::Engine as _;
use std::path::PathBuf;

fn main() {
    let Some(root) = std::env::args().nth(1).map(PathBuf::from) else {
        eprintln!("usage: test_webdav <folder to keep files in>");
        std::process::exit(2);
    };
    std::fs::create_dir_all(&root).expect("the folder could not be made");
    let port = std::env::var("KAMOME_TEST_PORT").unwrap_or_else(|_| "0".into());
    let http = tiny_http::Server::http(format!("127.0.0.1:{port}")).expect("the server could not start");
    println!("URL=http://{}/Photos", http.server_addr());
    let wanted = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("ana:test-pass"));
    for mut request in http.incoming_requests() {
        let header = |name: &'static str| request.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.to_string());
        let method = request.method().to_string().to_uppercase();
        let signed_in = header("Authorization").as_deref() == Some(wanted.as_str());
        let only_new = header("If-None-Match").as_deref() == Some("*");
        // Each part of the address is one name; none may climb out.
        let parts: Vec<String> = request.url().split('/').filter(|p| !p.is_empty()).map(percent).collect();
        let safe = parts.iter().all(|p| p != ".." && p != "." && !p.contains('/'));
        let path = parts.iter().fold(root.clone(), |dir, part| dir.join(part));
        let mut body = Vec::new();
        let _ = request.as_reader().read_to_end(&mut body);
        let code = if !signed_in {
            401
        } else if !safe {
            400
        } else if method == "MKCOL" {
            if path.is_dir() {
                405
            } else if !path.parent().map(|p| p.is_dir()).unwrap_or(false) {
                409
            } else if std::fs::create_dir(&path).is_ok() {
                201
            } else {
                500
            }
        } else if method == "PUT" {
            if !path.parent().map(|p| p.is_dir()).unwrap_or(false) {
                409
            } else if only_new && path.exists() {
                412
            } else if std::fs::write(&path, &body).is_ok() {
                201
            } else {
                500
            }
        } else {
            400
        };
        println!("{code} {method} {}", request.url());
        let _ = request.respond(tiny_http::Response::empty(code));
    }
}

/// "%20" back to a space, and so on.
fn percent(part: &str) -> String {
    let bytes = part.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%' && i + 2 < bytes.len()).then(|| part.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
