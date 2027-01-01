//! Backing the library up to your own server: Nextcloud, or anything else
//! that speaks WebDAV.
//!
//! Backup only adds. Each photo is sent once, to a folder for its year and
//! month; nothing on the server is ever changed or deleted, so a photo you
//! remove from the library stays in the backup. The password is handed in
//! for each run and is never written down by the engine.

use crate::store::{Photo, Store};
use crate::{Error, Result};
use chrono::Datelike;
use reqwest::blocking::{Client, RequestBuilder};
use reqwest::{Method, StatusCode, Url};
use std::collections::HashSet;
use std::fs::File;
use std::time::Duration;

/// A server to back up to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub id: i64,
    /// The folder on the server, such as
    /// `https://cloud.example.com/remote.php/dav/files/ana/Photos`.
    pub url: String,
    pub user: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackupReport {
    /// Photos sent in this run.
    pub sent: u32,
    /// Photos the server already had.
    pub already: u32,
    /// Photos that could not be sent; the run went on without them.
    pub failed: u32,
    /// Why the run ended early, if it did: the rest is left for next time.
    pub stopped: Option<String>,
}

/// Checks an address before it is kept or used. It must be https: the one
/// exception is a server on this same computer, for testing.
pub fn check_address(url: &str) -> Result<Url> {
    let parsed = Url::parse(url.trim()).map_err(|_| Error::Other("that is not a web address".into()))?;
    let local = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    match parsed.scheme() {
        "https" => {}
        "http" if local => {}
        "http" => return Err(Error::Other("the address must start with https://, so the password and photos are sent encrypted".into())),
        _ => return Err(Error::Other("the address must start with https://".into())),
    }
    if parsed.host_str().is_none() || parsed.cannot_be_a_base() {
        return Err(Error::Other("that is not a web address".into()));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(Error::Other("leave the user name and password out of the address".into()));
    }
    Ok(parsed)
}

fn mkcol() -> Method {
    Method::from_bytes(b"MKCOL").unwrap_or(Method::PUT)
}

struct Session<'a> {
    client: Client,
    base: Url,
    user: &'a str,
    password: &'a str,
    made: HashSet<String>,
}

/// What became of one request, as far as the run is concerned.
enum Sent {
    Done,
    /// Something is already there under that name.
    Taken,
    /// This one failed, but the next may not.
    Failed,
    /// No point going on.
    Stop(String),
}

impl Session<'_> {
    /// The address of something under the backup folder. Each part is one
    /// name, so a name with a slash or a question mark in it stays a name.
    fn at(&self, parts: &[&str]) -> Result<Url> {
        let mut url = self.base.clone();
        url.path_segments_mut().map_err(|_| Error::Other("that is not a web address".into()))?.pop_if_empty().extend(parts);
        Ok(url)
    }

    fn send(&self, request: RequestBuilder) -> Sent {
        // Redirects are not followed (see `session`), so the password only
        // ever goes to the server it was given for.
        match request.basic_auth(self.user, Some(self.password)).send() {
            Err(e) if e.is_connect() || e.is_timeout() => Sent::Stop("the server could not be reached".into()),
            Err(_) => Sent::Failed,
            Ok(reply) => match reply.status() {
                s if s.is_success() => Sent::Done,
                StatusCode::UNAUTHORIZED => Sent::Stop("the server did not accept the user name and password".into()),
                StatusCode::FORBIDDEN => Sent::Stop("the server does not let this account write there".into()),
                StatusCode::INSUFFICIENT_STORAGE => Sent::Stop("the server is out of space".into()),
                StatusCode::PRECONDITION_FAILED | StatusCode::METHOD_NOT_ALLOWED => Sent::Taken,
                s if s.is_redirection() => Sent::Stop("the server sent us to another address; use that address instead".into()),
                StatusCode::NOT_FOUND | StatusCode::CONFLICT => Sent::Stop("the folder was not found on the server".into()),
                _ => Sent::Failed,
            },
        }
    }

    /// Makes a folder unless it is there already.
    fn folder(&mut self, parts: &[&str]) -> Sent {
        let key = parts.join("/");
        if self.made.contains(&key) {
            return Sent::Done;
        }
        let Ok(url) = self.at(parts) else { return Sent::Failed };
        match self.send(self.client.request(mkcol(), url)) {
            Sent::Done | Sent::Taken => {
                self.made.insert(key);
                Sent::Done
            }
            other => other,
        }
    }

    /// Sends a file, only if nothing is there under that name.
    fn put(&self, parts: &[&str], photo: &Photo) -> Sent {
        let (Ok(url), Ok(file)) = (self.at(parts), File::open(&photo.path)) else { return Sent::Failed };
        self.send(self.client.put(url).header("If-None-Match", "*").header("Content-Length", photo.size).body(file))
    }
}

fn session<'a>(target: &Target, password: &'a str, user: &'a str) -> Result<Session<'a>> {
    let base = check_address(&target.url)?;
    let mut builder = Client::builder();
    if base.scheme() == "http" {
        // A test server on this computer is not reached through a proxy.
        builder = builder.no_proxy();
    }
    let client = builder
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(20))
        // No limit on the whole request: a long video takes as long as it takes.
        .timeout(None)
        .build()
        .map_err(|e| Error::Other(e.to_string()))?;
    Ok(Session { client, base, user, password, made: HashSet::new() })
}

/// Checks that the server can be reached and signed in to, making the
/// backup folder if it is not there. Nothing else is sent.
pub fn test(target: &Target, password: &str) -> Result<()> {
    let mut session = session(target, password, &target.user)?;
    match session.folder(&[]) {
        Sent::Done | Sent::Taken => Ok(()),
        Sent::Stop(why) => Err(Error::Other(why)),
        Sent::Failed => Err(Error::Other("the server did not accept the backup folder".into())),
    }
}

/// The name a photo is sent under when its own is taken by another file:
/// "IMG_0001 (1a2b3c4d).JPG", from the start of its fingerprint.
fn second_name(photo: &Photo) -> String {
    let mark = &photo.hash[..photo.hash.len().min(8)];
    match photo.name.rsplit_once('.') {
        Some((stem, ending)) => format!("{stem} ({mark}).{ending}"),
        None => format!("{} ({mark})", photo.name),
    }
}

/// Sends every photo and video the server does not have yet, oldest
/// first. `progress` is told how many have been dealt with and how many
/// there are; returning false from it stops the run after the photo in
/// hand.
pub fn backup(store: &Store, target: &Target, password: &str, mut progress: impl FnMut(u32, u32) -> bool) -> Result<BackupReport> {
    let mut session = session(target, password, &target.user)?;
    let mut report = BackupReport::default();
    let waiting = store.not_backed_up(target.id)?;
    report.already = store.backed_up_count(target.id)?;
    if waiting.is_empty() {
        return Ok(report);
    }
    match session.folder(&[]) {
        Sent::Done | Sent::Taken => {}
        Sent::Stop(why) => {
            report.stopped = Some(why);
            return Ok(report);
        }
        Sent::Failed => {
            report.stopped = Some("the server did not accept the backup folder".into());
            return Ok(report);
        }
    }
    let total = waiting.len() as u32;
    // Two copies of one photo are sent once.
    let mut this_run = HashSet::new();
    for (n, photo) in waiting.iter().enumerate() {
        if !progress(n as u32, total) {
            report.stopped = Some("stopped".into());
            break;
        }
        if !this_run.insert(photo.hash.clone()) {
            continue;
        }
        let day = photo.day();
        let (year, month) = (format!("{:04}", day.year()), format!("{:04}-{:02}", day.year(), day.month()));
        let mut outcome = match session.folder(&[&year]) {
            Sent::Done => session.folder(&[&year, &month]),
            other => other,
        };
        let mut name = photo.name.clone();
        if let Sent::Done = outcome {
            outcome = session.put(&[&year, &month, &name], photo);
            if let Sent::Taken = outcome {
                // Another file has that name. Under the second name, a
                // file that is already there can only be this same photo,
                // sent in a run whose record was lost.
                name = second_name(photo);
                outcome = match session.put(&[&year, &month, &name], photo) {
                    Sent::Taken => Sent::Done,
                    other => other,
                };
            }
        }
        match outcome {
            Sent::Done => {
                store.mark_backed_up(target.id, &photo.hash, &format!("{year}/{month}/{name}"))?;
                report.sent += 1;
            }
            Sent::Taken | Sent::Failed => report.failed += 1,
            Sent::Stop(why) => {
                report.stopped = Some(why);
                break;
            }
        }
    }
    progress(report.sent + report.failed, total);
    Ok(report)
}
