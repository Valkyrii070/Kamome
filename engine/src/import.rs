//! Bringing photos in from a phone, a camera card or any other folder.
//!
//! Import copies. The place the photos come from is only read: nothing
//! there is changed or removed. In the library folder it only adds new
//! files: it never writes over a file that is already there.

use crate::meta::{self, kind_of};
use crate::scan::fingerprint;
use crate::store::Store;
use crate::{Error, Result};
use chrono::Datelike;
use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Files copied into the library.
    pub copied: u32,
    /// Files the library has, or once had, a copy of: left where they are.
    pub already: u32,
    /// Files that could not be read or copied.
    pub failed: u32,
}

/// A phone or camera that is plugged in and can be imported from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// What to call it, such as "Apple iPhone".
    pub name: String,
    /// Its camera folder.
    pub path: PathBuf,
}

/// Where this desktop puts phones, cameras and cards when they are
/// plugged in.
pub fn usual_places() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
        out.push(PathBuf::from(dir).join("gvfs"));
    }
    if let Ok(user) = std::env::var("USER") {
        out.push(PathBuf::from("/run/media").join(&user));
        out.push(PathBuf::from("/media").join(&user));
    }
    out
}

/// The phones, cameras and cards found under `places`: anything with a
/// camera folder (DCIM) at its top, or one level down, as a phone that
/// shows several stores has it.
pub fn sources(places: &[PathBuf]) -> Vec<Source> {
    let mut out = Vec::new();
    for place in places {
        let Ok(devices) = fs::read_dir(place) else { continue };
        for device in devices.flatten() {
            let top = device.path();
            let mut found = Vec::new();
            if top.join("DCIM").is_dir() {
                found.push(top.join("DCIM"));
            } else if let Ok(inner) = fs::read_dir(&top) {
                found.extend(inner.flatten().map(|e| e.path().join("DCIM")).filter(|p| p.is_dir()));
            }
            for path in found {
                out.push(Source { name: device_name(&device.file_name().to_string_lossy()), path });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// "gphoto2:host=Apple_Inc._iPhone_0000" as "Apple Inc. iPhone": the
/// maker and model, without the serial number.
fn device_name(raw: &str) -> String {
    let host = raw.split_once("host=").map(|(_, h)| h).unwrap_or(raw);
    let host = host.split(',').next().unwrap_or(host);
    let words: Vec<&str> = host.split(['_', ' ']).filter(|w| !w.is_empty()).collect();
    // A last word that is one long run of letters and digits is a serial.
    let keep = match words.last() {
        Some(last) if words.len() > 1 && last.len() >= 8 && last.chars().all(|c| c.is_ascii_alphanumeric()) && last.chars().any(|c| c.is_ascii_digit()) => {
            &words[..words.len() - 1]
        }
        _ => &words[..],
    };
    keep.join(" ")
}

/// A name in `dir` that no file has yet: the wanted one, or it with
/// " (2)", " (3)" and so on before the ending.
fn free_name(dir: &Path, wanted: &str) -> PathBuf {
    let first = dir.join(wanted);
    if !first.exists() {
        return first;
    }
    let (stem, ending) = match wanted.rsplit_once('.') {
        Some((stem, ending)) => (stem, format!(".{ending}")),
        None => (wanted, String::new()),
    };
    (2..).map(|n| dir.join(format!("{stem} ({n}){ending}"))).find(|p| !p.exists()).unwrap_or(first)
}

/// Copies every photo and video under `from` that the library has never
/// had into `into`, in a folder for its year and month (2026/2026-07),
/// then records the new files.
///
/// `into` must be one of the library's folders, or inside one. A file the
/// library has or once had (told by its contents, not its name) is passed
/// over, so importing again brings only what is new, and a photo you
/// removed from the library does not come back.
///
/// `progress` is told how many files have been looked at, and how many
/// there are.
pub fn import(store: &Store, from: &Path, into: &Path, mut progress: impl FnMut(u32, u32)) -> Result<ImportReport> {
    let into = fs::canonicalize(into).map_err(|_| Error::Io(format!("{} is not a folder", into.display())))?;
    let inside = store.folders()?.iter().any(|f| into.starts_with(&f.path));
    if !inside {
        return Err(Error::Other(format!("{} is not in the library; add it first", into.display())));
    }
    let from = fs::canonicalize(from).map_err(|_| Error::Io(format!("{} cannot be opened", from.display())))?;
    if from.starts_with(&into) || into.starts_with(&from) {
        return Err(Error::Other("the folder to import from and the folder to import into overlap".into()));
    }

    let mut report = ImportReport::default();
    let mut files = Vec::new();
    let walk = WalkDir::new(&from).follow_links(false).into_iter().filter_entry(|e| {
        e.depth() == 0 || !e.file_name().to_str().map(|n| n.starts_with('.')).unwrap_or(false)
    });
    for entry in walk {
        match entry {
            Ok(entry) if entry.file_type().is_file() && kind_of(entry.path()).is_some() => files.push(entry.into_path()),
            Ok(_) => {}
            Err(_) => report.failed += 1,
        }
    }
    files.sort();

    let total = files.len() as u32;
    let mut this_time = HashSet::new();
    for (n, path) in files.iter().enumerate() {
        progress(n as u32 + 1, total);
        let (Some(kind), Some(name)) = (kind_of(path), path.file_name().and_then(|n| n.to_str())) else {
            report.failed += 1;
            continue;
        };
        let Ok(hash) = fingerprint(path) else {
            report.failed += 1;
            continue;
        };
        if store.knows(&hash)? || !this_time.insert(hash.clone()) {
            report.already += 1;
            continue;
        }
        let modified = fs::metadata(path).and_then(|m| m.modified()).ok();
        let file_wall = modified
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| meta::wall_clock(d.as_secs() as i64))
            .unwrap_or(0);
        let taken = meta::read(path, kind).taken.unwrap_or(file_wall);
        let day = chrono::DateTime::from_timestamp(taken, 0).map(|t| t.date_naive()).unwrap_or_default();
        let dir = into.join(format!("{:04}", day.year())).join(format!("{:04}-{:02}", day.year(), day.month()));
        if copy_in(path, &dir, name, &hash, modified).is_err() {
            report.failed += 1;
            continue;
        }
        report.copied += 1;
    }
    if report.copied > 0 {
        crate::scan::scan(store, |_| {})?;
    }
    Ok(report)
}

/// Copies one file into `dir` under a name nothing there has, by way of
/// a part file, so that a copy cut short never looks like a photo. The
/// copy is checked against the original's fingerprint and keeps its date.
fn copy_in(from: &Path, dir: &Path, name: &str, hash: &str, modified: Option<std::time::SystemTime>) -> Result<()> {
    fs::create_dir_all(dir)?;
    let part = dir.join(format!(".{name}.{}.part", std::process::id()));
    let done = (|| -> Result<()> {
        fs::copy(from, &part)?;
        if fingerprint(&part)? != hash {
            return Err(Error::Io(format!("{name} did not copy whole")));
        }
        if let Some(when) = modified {
            File::options().write(true).open(&part)?.set_modified(when)?;
        }
        let to = free_name(dir, name);
        // hard_link fails if something took the name meanwhile, where a
        // rename would write over it.
        match fs::hard_link(&part, &to) {
            Ok(()) => fs::remove_file(&part)?,
            Err(_) if !to.exists() => fs::rename(&part, &to)?,
            Err(e) => return Err(e.into()),
        }
        Ok(())
    })();
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names_lose_their_serial() {
        assert_eq!(device_name("gphoto2:host=Apple_Inc._iPhone_00008110001A2B3C4D5E"), "Apple Inc. iPhone");
        assert_eq!(device_name("afc:host=00008110001A2B3C4D5E"), "00008110001A2B3C4D5E");
        assert_eq!(device_name("EOS_DIGITAL"), "EOS DIGITAL");
    }
}
