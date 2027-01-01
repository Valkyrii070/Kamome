//! Looking through the library's folders for photos and videos.
//!
//! A scan only reads. It never changes, moves or deletes anything in your
//! photo folders.

use crate::error::Result;
use crate::meta::{self, kind_of};
use crate::store::{Seen, Store};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// Files new to the library.
    pub added: u32,
    /// Known files whose contents changed.
    pub changed: u32,
    pub unchanged: u32,
    /// Files that were in the library and are no longer in their folder.
    pub missing: u32,
    /// Files that could not be read, and folders that could not be opened.
    pub unreadable: u32,
}

/// The file's fingerprint, read in pieces so a large video does not have
/// to fit in memory.
pub(crate) fn fingerprint(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Brings the library in step with its folders: new files are added,
/// changed ones read again, and ones that are gone marked missing. A file
/// that has not changed since the last scan is not opened at all.
///
/// `progress` is told how many files have been looked at so far.
pub fn scan(store: &Store, mut progress: impl FnMut(u32)) -> Result<ScanReport> {
    let mut report = ScanReport::default();
    let mut looked = 0u32;
    for folder in store.folders()? {
        let known = store.known(folder.id)?;
        let mut seen: HashSet<String> = HashSet::new();
        // The whole folder could not be reached (a drive not plugged in):
        // its photos are left as they are, not marked missing.
        if std::fs::read_dir(&folder.path).is_err() {
            report.unreadable += 1;
            continue;
        }
        store.in_one_go(|| {
            // Links are not followed, and folders whose name starts with a
            // dot (trash, caches, app data) are passed over.
            let walk = WalkDir::new(&folder.path).follow_links(false).into_iter().filter_entry(|e| {
                e.depth() == 0 || !e.file_name().to_str().map(|n| n.starts_with('.')).unwrap_or(false)
            });
            for entry in walk {
                let Ok(entry) = entry else {
                    report.unreadable += 1;
                    continue;
                };
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                let (Some(kind), Some(text), Some(name)) = (kind_of(path), path.to_str(), entry.file_name().to_str()) else {
                    continue;
                };
                looked += 1;
                progress(looked);
                let Ok(info) = entry.metadata() else {
                    report.unreadable += 1;
                    continue;
                };
                let mtime = info
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                seen.insert(text.to_string());
                let before = known.get(text);
                if let Some((size, when, missing)) = before {
                    if *size == info.len() && *when == mtime {
                        if *missing {
                            store.set_missing(text, false)?;
                        }
                        report.unchanged += 1;
                        continue;
                    }
                }
                let Ok(hash) = fingerprint(path) else {
                    report.unreadable += 1;
                    continue;
                };
                let meta = meta::read(path, kind);
                let new = store.record(&Seen {
                    folder_id: folder.id,
                    path: text,
                    name,
                    kind,
                    size: info.len(),
                    mtime,
                    hash: &hash,
                    meta: &meta,
                    file_wall: meta::wall_clock(mtime),
                })?;
                match (new, before.is_some()) {
                    (true, _) => report.added += 1,
                    (false, true) => report.changed += 1,
                    // A photo that had gone missing, found under a new name.
                    (false, false) => report.unchanged += 1,
                }
            }
            for (path, (_, _, missing)) in &known {
                // A photo found again under a new name is no longer at
                // this path in the library, and is not missing.
                if !seen.contains(path) && !missing && store.set_missing(path, true)? {
                    report.missing += 1;
                }
            }
            Ok(())
        })?;
    }
    // Photos recorded before the engine knew place names get theirs now.
    store.name_places()?;
    Ok(report)
}
